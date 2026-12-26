use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
pub enum Access {
    #[default]
    Inactive,
    Active {
        expires: u64,
    },
    Expired,
    NotYetValid,
    Invalid,
    Development,
}

impl Access {
    pub fn is_insider(self) -> bool {
        matches!(self, Self::Active { .. } | Self::Development)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Interface {
    Classic,
    #[default]
    Modern,
}

impl Interface {
    pub fn resolve(preference: &str) -> Self {
        if preference == "classic" {
            Self::Classic
        } else {
            Self::Modern
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Classic => "classic",
            Self::Modern => "modern",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modern_is_public_and_classic_is_explicit() {
        for choice in ["", "modern", "unknown"] {
            assert_eq!(Interface::resolve(choice), Interface::Modern);
        }
        assert_eq!(Interface::resolve("classic"), Interface::Classic);
        assert!(!Access::Expired.is_insider());
        assert!(Access::Active { expires: 42 }.is_insider());
    }
}
