use std::path::{Path, PathBuf};

use windows::Win32::Foundation::{CloseHandle, ERROR_CANCELLED, RPC_E_CHANGED_MODE, VARIANT_TRUE};
use windows::Win32::NetworkManagement::WindowsFirewall::{
    INetFwPolicy2, INetFwRule, INetFwRules, NET_FW_ACTION_ALLOW, NET_FW_ACTION_BLOCK, NET_FW_IP_PROTOCOL_ANY,
    NET_FW_IP_PROTOCOL_TCP, NET_FW_PROFILE_TYPE2, NET_FW_PROFILE2_DOMAIN, NET_FW_PROFILE2_PRIVATE,
    NET_FW_PROFILE2_PUBLIC, NET_FW_RULE_DIR_IN, NetFwPolicy2, NetFwRule,
};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize,
    IDispatch,
};
use windows::Win32::System::Environment::ExpandEnvironmentStringsW;
use windows::Win32::System::Ole::IEnumVARIANT;
use windows::Win32::System::Threading::{GetExitCodeProcess, INFINITE, WaitForSingleObject};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Shell::{
    SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW,
};
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, SW_HIDE};
use windows::core::{BSTR, Error, HSTRING, Interface, Result, w};

use crate::{ALLOW, Access, FORGET, Profile, access};

/// The name in the list of Windows Firewall.
const NAME: &str = "Music: phones on the home network";

/// The rules of Windows Firewall for one program. Those of other programs are never changed.
pub struct Rules {
    policy: INetFwPolicy2,
    rules: INetFwRules,
    program: PathBuf,
    // Last, because COM must outlive the objects above.
    _com: Com,
}

impl Rules {
    pub fn of(program: &Path) -> Result<Self> {
        let com = Com::start()?;
        let policy: INetFwPolicy2 = unsafe { CoCreateInstance(&NetFwPolicy2, None, CLSCTX_INPROC_SERVER)? };
        let rules = unsafe { policy.Rules()? };
        Ok(Self { policy, rules, program: program.into(), _com: com })
    }

    pub fn of_this_program() -> Result<Self> {
        Self::of(&std::env::current_exe()?)
    }

    pub fn access(&self) -> Result<Access> {
        let mine = self.incoming()?;
        let profile = |kind| self.profile(kind, &mine);
        Ok(access(
            profile(NET_FW_PROFILE2_PRIVATE)?,
            &[profile(NET_FW_PROFILE2_DOMAIN)?, profile(NET_FW_PROFILE2_PUBLIC)?],
        ))
    }

    fn profile(&self, kind: NET_FW_PROFILE_TYPE2, mine: &[INetFwRule]) -> Result<Profile> {
        let policy = &self.policy;
        let mut profile = unsafe {
            Profile {
                active: policy.CurrentProfileTypes()? & kind.0 != 0,
                firewall: policy.get_FirewallEnabled(kind)?.as_bool(),
                blocks_everything: policy.get_BlockAllInboundTraffic(kind)?.as_bool(),
                allowed: false,
                blocked: false,
            }
        };
        for rule in mine {
            unsafe {
                let protocol = rule.Protocol()?;
                // Finding each other also needs UDP, but the pairing code has the address in it.
                let counts = rule.Enabled()?.as_bool()
                    && rule.Profiles()? & kind.0 != 0
                    && (protocol == NET_FW_IP_PROTOCOL_TCP.0 || protocol == NET_FW_IP_PROTOCOL_ANY.0);
                match rule.Action()? {
                    NET_FW_ACTION_ALLOW => profile.allowed |= counts,
                    _ => profile.blocked |= counts,
                }
            }
        }
        Ok(profile)
    }

    /// Lets devices in the same private network connect. Needs an administrator.
    pub fn allow(&self) -> Result<()> {
        for rule in self.incoming()? {
            if unsafe { rule.Action()? == NET_FW_ACTION_BLOCK || rule.Name()? == NAME } {
                self.remove(&rule)?;
            }
        }
        unsafe {
            let rule: INetFwRule = CoCreateInstance(&NetFwRule, None, CLSCTX_INPROC_SERVER)?;
            rule.SetName(&NAME.into())?;
            rule.SetDescription(&"Lets paired phones get music from this computer.".into())?;
            rule.SetApplicationName(&BSTR::from(&*self.program.to_string_lossy()))?;
            rule.SetProtocol(NET_FW_IP_PROTOCOL_ANY.0)?;
            rule.SetDirection(NET_FW_RULE_DIR_IN)?;
            rule.SetRemoteAddresses(&"LocalSubnet".into())?;
            rule.SetProfiles(NET_FW_PROFILE2_PRIVATE.0)?;
            rule.SetAction(NET_FW_ACTION_ALLOW)?;
            rule.SetEnabled(VARIANT_TRUE)?;
            self.rules.Add(&rule)
        }
    }

    /// Removes all rules for incoming connections to the program. Needs an administrator.
    pub fn forget(&self) -> Result<()> {
        self.incoming()?.iter().try_for_each(|rule| self.remove(rule))
    }

    /// Rules can only be removed by name, and other programs may have one of the same name. So it
    /// first gets a name that nothing else has.
    fn remove(&self, rule: &INetFwRule) -> Result<()> {
        let name = BSTR::from(format!("{NAME} (to be removed by {})", std::process::id()));
        unsafe {
            rule.SetName(&name)?;
            self.rules.Remove(&name)
        }
    }

    /// The rules for incoming connections to the program.
    fn incoming(&self) -> Result<Vec<INetFwRule>> {
        let program = self.program.to_string_lossy().to_lowercase();
        let mut found = vec![];
        unsafe {
            let all: IEnumVARIANT = self.rules._NewEnum()?.cast()?;
            loop {
                let mut item = [VARIANT::default()];
                let mut count = 0;
                all.Next(&mut item, &mut count).ok()?;
                if count == 0 {
                    return Ok(found);
                }
                let rule: INetFwRule = IDispatch::try_from(&item[0])?.cast()?;
                if rule.Direction()? == NET_FW_RULE_DIR_IN
                    && expand(&rule.ApplicationName()?).to_lowercase() == program
                {
                    found.push(rule);
                }
            }
        }
    }
}

/// Rules can name a program as `%ProgramFiles%\...`.
fn expand(path: &BSTR) -> String {
    let path = String::from_utf16_lossy(path);
    if !path.contains('%') {
        return path;
    }
    let source = HSTRING::from(&path);
    let mut expanded = vec![0; 32_768];
    match unsafe { ExpandEnvironmentStringsW(&source, Some(&mut expanded)) } as usize {
        length if (1..=expanded.len()).contains(&length) => String::from_utf16_lossy(&expanded[..length - 1]),
        _ => path,
    }
}

/// Lets Windows ask the user for permission, then allows this program. Returns false if the user
/// said no.
pub fn request_access() -> Result<bool> {
    let _com = Com::start()?;
    let program = HSTRING::from(std::env::current_exe()?.as_os_str());
    let arguments = HSTRING::from(ALLOW);
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC,
        // Without a window, the question can end up as a blinking icon in the taskbar.
        hwnd: unsafe { GetForegroundWindow() },
        lpVerb: w!("runas"),
        lpFile: windows::core::PCWSTR(program.as_ptr()),
        lpParameters: windows::core::PCWSTR(arguments.as_ptr()),
        nShow: SW_HIDE.0,
        ..Default::default()
    };
    unsafe {
        match ShellExecuteExW(&mut info) {
            Err(e) if e.code() == ERROR_CANCELLED.to_hresult() => return Ok(false),
            result => result?,
        }
        let mut code = 0;
        WaitForSingleObject(info.hProcess, INFINITE);
        let result = GetExitCodeProcess(info.hProcess, &mut code);
        let _ = CloseHandle(info.hProcess);
        result?;
        windows::core::HRESULT(code as i32).ok()?;
    }
    Ok(true)
}

/// Does what a command line asks for, or returns None if it is not about the firewall. Otherwise
/// the result is the exit code, 0 or the error.
pub fn run_command(arguments: &str) -> Option<i32> {
    let result = match arguments.trim() {
        ALLOW => Rules::of_this_program().and_then(|rules| rules.allow()),
        FORGET => Rules::of_this_program().and_then(|rules| rules.forget()),
        _ => return None,
    };
    Some(result.map_or_else(|e: Error| e.code().0, |()| 0))
}

/// COM on this thread. Holds whether it was started here.
struct Com(bool);

impl Com {
    fn start() -> Result<Self> {
        match unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) } {
            // Someone else has started it in another mode, which works as well.
            RPC_E_CHANGED_MODE => Ok(Self(false)),
            result => result.ok().map(|()| Self(true)),
        }
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        if self.0 {
            unsafe { CoUninitialize() };
        }
    }
}
