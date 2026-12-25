//! Whether the system lets phones connect. Only Windows is known to stop them.

use anyhow::Result;

pub enum FirewallAccess {
    Open,
    /// Windows Firewall keeps phones out. [`allow_phones`] changes that.
    Blocked,
    /// Windows takes the network for a public one. Only the user should change that.
    PublicNetwork,
    /// The user has told Windows to refuse all connections.
    BlocksEverything,
}

#[cfg(windows)]
pub fn firewall_access() -> Result<FirewallAccess> {
    use music_firewall::Access;
    Ok(match music_firewall::Rules::of_this_program()?.access()? {
        Access::Open => FirewallAccess::Open,
        Access::Blocked => FirewallAccess::Blocked,
        Access::PublicNetwork => FirewallAccess::PublicNetwork,
        Access::BlocksEverything => FirewallAccess::BlocksEverything,
    })
}

/// Asks the user for administrator rights and lets this program through the firewall in private
/// networks. Returns false if the user said no.
#[cfg(windows)]
pub fn allow_phones() -> Result<bool> {
    Ok(music_firewall::request_access()?)
}

#[cfg(not(windows))]
pub fn firewall_access() -> Result<FirewallAccess> {
    Ok(FirewallAccess::Open)
}

#[cfg(not(windows))]
pub fn allow_phones() -> Result<bool> {
    Ok(true)
}
