use std::borrow::Borrow;
use std::fmt;
use std::ops::Deref;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

const ITEM_BYTES: usize = 200;
const SLUG_BYTES: usize = 40;
const TURN_BYTES: usize = 64;

pub(crate) fn new_id(prefix: &str) -> Result<String, String> {
    crate::workspace::os_random_hex(16)
        .map(|hex| format!("{prefix}-{hex}"))
        .map_err(|error| error.to_string())
}

macro_rules! text_id {
    ($name:ident) => {
        #[derive(
            Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema,
        )]
        #[serde(try_from = "String", into = "String")]
        #[schemars(with = "String", inline)]
        pub(crate) struct $name(String);

        impl TryFrom<String> for $name {
            type Error = String;

            fn try_from(text: String) -> Result<Self, String> {
                Self::parse(&text)
            }
        }

        impl From<$name> for String {
            fn from(id: $name) -> String {
                id.0
            }
        }

        impl Deref for $name {
            type Target = str;

            fn deref(&self) -> &str {
                &self.0
            }
        }

        impl Borrow<str> for $name {
            fn borrow(&self) -> &str {
                &self.0
            }
        }

        impl PartialEq<str> for $name {
            fn eq(&self, other: &str) -> bool {
                self.0 == other
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str(&self.0)
            }
        }

        impl rusqlite::ToSql for $name {
            fn to_sql(&self) -> rusqlite::Result<rusqlite::types::ToSqlOutput<'_>> {
                self.0.to_sql()
            }
        }
    };
}

text_id!(ItemId);
text_id!(TargetSlug);
text_id!(TurnId);

impl ItemId {
    pub(crate) fn parse(text: &str) -> Result<Self, String> {
        let id = text.trim();
        if id.is_empty() || id.len() > ITEM_BYTES || id.chars().any(char::is_control) {
            return Err(format!(
                "an item id is a short name on one line, such as lec08.6; found {text:?}"
            ));
        }
        Ok(Self(id.to_owned()))
    }
}

impl TargetSlug {
    pub(crate) fn parse(text: &str) -> Result<Self, String> {
        let slug = text.trim().to_lowercase();
        if slug.is_empty()
            || slug.len() > SLUG_BYTES
            || slug.starts_with(['-', '_'])
            || !slug
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
        {
            return Err(format!(
                "target {slug:?} is not a short slug: use lowercase letters, digits and hyphens, such as test-2"
            ));
        }
        Ok(Self(slug))
    }
}

impl TurnId {
    pub(crate) fn parse(text: &str) -> Result<Self, String> {
        if !text.starts_with('t')
            || text.len() > TURN_BYTES
            || !text.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
        {
            return Err(format!("a turn id begins with t; found {text:?}"));
        }
        Ok(Self(text.to_owned()))
    }

    pub(crate) fn new() -> Result<Self, String> {
        new_id("t").map(Self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_id_from_the_tutor_is_trimmed_and_can_name_no_other_file_or_line() {
        assert_eq!(&*ItemId::parse(" sign of b ").unwrap(), "sign of b");
        for bad in ["", "  ", "a\nb", "a\tb", &"x".repeat(201)] {
            assert!(ItemId::parse(bad).is_err(), "{bad:?}");
            assert!(serde_json::from_value::<ItemId>(bad.into()).is_err());
        }
        assert_eq!(&*TargetSlug::parse(" Midterm-1 ").unwrap(), "midterm-1");
        for bad in ["", "-x", "_x", "a b", "a/b", "../x", ".x", &"x".repeat(41)] {
            assert!(TargetSlug::parse(bad).is_err(), "{bad:?}");
        }
    }
}
