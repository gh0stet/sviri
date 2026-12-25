//! Tells whether Windows Firewall lets phones connect to this program, and makes it so.
//!
//! Windows asks the user once per program. After a "no" it keeps a rule that blocks the program
//! and never asks again. Changing rules needs an administrator, so [`request_access`] starts the
//! program a second time, with [`ALLOW`], and Windows asks the user for permission.

#[cfg(windows)]
mod rules;
#[cfg(windows)]
pub use rules::{Rules, request_access, run_command};

/// Command line that makes the program allow itself through the firewall and end.
pub const ALLOW: &str = "--allow-phones";
/// Command line that makes the program remove its firewall rules and end.
pub const FORGET: &str = "--forget-phones";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    Open,
    /// Nothing lets phones in, or a rule keeps them out. [`request_access`] helps.
    Blocked,
    /// Phones could connect if Windows did not take the network for a public one.
    PublicNetwork,
    /// The user has told Windows to refuse all connections, whatever the rules say.
    BlocksEverything,
}

/// What Windows does with incoming connections in one kind of network.
#[derive(Clone, Copy, Debug)]
pub struct Profile {
    /// The computer is in such a network now.
    pub active: bool,
    pub firewall: bool,
    pub blocks_everything: bool,
    pub allowed: bool,
    pub blocked: bool,
}

impl Profile {
    fn open(self) -> bool {
        !self.firewall || (!self.blocks_everything && self.allowed && !self.blocked)
    }
}

/// `private` is the kind of network that our rule is for, `others` are the domain and public ones.
pub fn access(private: Profile, others: &[Profile]) -> Access {
    // Virtual machines and VPNs have networks of their own, so several can be active. The phone
    // comes in through one of them.
    if private.active && private.open() || others.iter().any(|p| p.active && p.open()) {
        Access::Open
    } else if private.firewall && private.blocks_everything {
        Access::BlocksEverything
    } else if !private.open() {
        Access::Blocked
    } else {
        Access::PublicNetwork
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NEW: Profile =
        Profile { active: false, firewall: true, blocks_everything: false, allowed: false, blocked: false };

    #[test]
    fn says_what_is_in_the_way() {
        let here = Profile { active: true, ..NEW };
        let allowed = Profile { allowed: true, ..NEW };
        // The user has not answered, or said no.
        assert_eq!(access(here, &[NEW]), Access::Blocked);
        assert_eq!(access(Profile { allowed: true, blocked: true, ..here }, &[NEW]), Access::Blocked);
        assert_eq!(access(Profile { allowed: true, ..here }, &[NEW]), Access::Open);
        // In a public network the missing rule comes first, then the network.
        assert_eq!(access(NEW, &[here]), Access::Blocked);
        assert_eq!(access(allowed, &[here]), Access::PublicNetwork);
        assert_eq!(access(allowed, &[Profile { allowed: true, ..here }]), Access::Open);
        // Without a firewall nothing is in the way.
        assert_eq!(access(Profile { firewall: false, ..here }, &[NEW]), Access::Open);
        let closed = Profile { blocks_everything: true, allowed: true, ..here };
        assert_eq!(access(closed, &[NEW]), Access::BlocksEverything);
    }
}
