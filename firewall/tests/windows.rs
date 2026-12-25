#![cfg(windows)]

use std::path::Path;
use std::process::Command;

use music_firewall::{Access, Rules};

fn powershell(script: &str) -> String {
    let output = Command::new("powershell").args(["-NoProfile", "-Command", script]).output().unwrap();
    assert!(output.status.success(), "{script}: {}", String::from_utf8_lossy(&output.stderr));
    String::from_utf8(output.stdout).unwrap().trim().into()
}

/// The rules for a program, as `name|action|profile|remote address`.
fn rules(program: &str) -> Vec<String> {
    let found = powershell(&format!(
        "Get-NetFirewallApplicationFilter -Program '{program}' -ErrorAction SilentlyContinue | \
         Get-NetFirewallRule | ForEach-Object {{ \
         $address = ($_ | Get-NetFirewallAddressFilter).RemoteAddress; \
         \"$($_.DisplayName)|$($_.Action)|$($_.Profile)|$address\" }}; exit 0"
    ));
    found.lines().map(|line| line.trim().to_owned()).collect()
}

/// Changes the real firewall, so it only runs when asked to: as an administrator, with
/// `cargo test -p music_firewall -- --ignored`.
#[test]
#[ignore = "changes Windows Firewall"]
fn a_no_becomes_a_yes_for_this_program_alone() {
    let (ours, other) = (r"C:\music-firewall-test\Music.exe", r"C:\music-firewall-test\Other.exe");
    let clean = || {
        powershell(
            "Remove-NetFirewallRule -DisplayName 'music firewall test' -ErrorAction SilentlyContinue; exit 0",
        )
    };
    clean();
    println!(
        "{}",
        powershell(
            "Get-NetFirewallProfile | Format-Table Name, Enabled, DefaultInboundAction; Get-NetConnectionProfile | Format-Table Name, NetworkCategory"
        )
    );
    let firewall = Rules::of(Path::new(ours)).unwrap();
    firewall.forget().unwrap();

    // What Windows leaves behind after a "no", in lower case as it does. The other program has
    // rules of the same name.
    for (program, protocol) in [(ours, "TCP"), (ours, "UDP"), (other, "TCP"), (other, "UDP")] {
        let program = program.to_lowercase();
        powershell(&format!(
            "New-NetFirewallRule -DisplayName 'music firewall test' -Program '{program}' \
             -Protocol {protocol} -Action Block -Profile Any"
        ));
    }
    let others = rules(other);
    assert_eq!(others.len(), 2);
    assert_eq!(firewall.access().unwrap(), Access::Blocked);

    // Twice, because the second time must not add a second rule.
    for _ in 0..2 {
        firewall.allow().unwrap();
        assert_eq!(rules(ours), ["Music: phones on the home network|Allow|Private|LocalSubnet"]);
    }
    let after = firewall.access().unwrap();
    println!("allowed: {after:?}");
    assert!(matches!(after, Access::Open | Access::PublicNetwork));

    firewall.forget().unwrap();
    assert!(rules(ours).is_empty());
    assert_eq!(rules(other), others);
    clean();
}
