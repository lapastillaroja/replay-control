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
    pub fn preview_enabled(self) -> bool {
        matches!(self, Self::Active { .. } | Self::Development)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Interface {
    #[default]
    Classic,
    Modern,
}

impl Interface {
    pub fn resolve(preference: &str, access: Access) -> Self {
        if preference == "modern" && access.preview_enabled() {
            Self::Modern
        } else {
            Self::Classic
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
    fn preview_requires_both_consent_and_access() {
        for access in [
            Access::Inactive,
            Access::Invalid,
            Access::Expired,
            Access::NotYetValid,
        ] {
            assert_eq!(Interface::resolve("modern", access), Interface::Classic);
        }
        for access in [Access::Development, Access::Active { expires: 42 }] {
            for choice in ["", "classic", "other"] {
                assert_eq!(Interface::resolve(choice, access), Interface::Classic);
            }
            assert_eq!(Interface::resolve("modern", access), Interface::Modern);
        }
    }
}
