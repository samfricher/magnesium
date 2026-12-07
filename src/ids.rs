use std::borrow::{Borrow, Cow};
use std::fmt;
use std::ops::Deref;

use schemars::{JsonSchema, Schema, SchemaGenerator, json_schema};
use serde::{Deserialize, Serialize};

const ITEM_BYTES: usize = 200;
const SLUG_BYTES: usize = 40;
const TURN_BYTES: usize = 64;
const RECEIPT_PREFIX: &str = "cmp_";
const RECEIPT_HEX: usize = 16;

macro_rules! text_id {
    ($name:ident) => {
        #[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
        #[serde(try_from = "String", into = "String")]
        pub(crate) struct $name(String);

        impl $name {
            pub(crate) fn as_str(&self) -> &str {
                &self.0
            }
        }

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

        impl AsRef<str> for $name {
            fn as_ref(&self) -> &str {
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

        impl PartialEq<&str> for $name {
            fn eq(&self, other: &&str) -> bool {
                self.0 == *other
            }
        }

        impl PartialEq<String> for $name {
            fn eq(&self, other: &String) -> bool {
                &self.0 == other
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str(&self.0)
            }
        }

        impl JsonSchema for $name {
            fn inline_schema() -> bool {
                true
            }

            fn schema_name() -> Cow<'static, str> {
                Cow::Borrowed("string")
            }

            fn json_schema(_: &mut SchemaGenerator) -> Schema {
                json_schema!({"type": "string"})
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
text_id!(ComputeReceipt);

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
        crate::learner::store::new_id("t")
            .map(Self)
            .map_err(|error| error.to_string())
    }
}

impl ComputeReceipt {
    pub(crate) fn parse(text: &str) -> Result<Self, String> {
        let receipt = text.trim();
        match receipt.strip_prefix(RECEIPT_PREFIX) {
            Some(hex)
                if hex.len() == RECEIPT_HEX
                    && hex
                        .chars()
                        .all(|c| c.is_ascii_digit() || ('a'..='f').contains(&c)) =>
            {
                Ok(Self(receipt.to_owned()))
            }
            _ => Err(format!(
                "a compute receipt is the receipt a compute call returned; found {text:?}"
            )),
        }
    }

    pub(crate) fn new() -> Result<Self, String> {
        crate::workspace::os_random_hex(RECEIPT_HEX / 2)
            .map(|hex| Self(format!("{RECEIPT_PREFIX}{hex}")))
            .map_err(|error| format!("compute: receipt entropy failed: {error}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_item_id_is_trimmed_and_holds_one_line() {
        assert_eq!(ItemId::parse(" lec08.6 ").unwrap(), "lec08.6");
        assert_eq!(ItemId::parse("sign of b").unwrap().as_str(), "sign of b");
        for bad in ["", "  ", "a\nb", "a\tb"] {
            assert!(ItemId::parse(bad).is_err(), "{bad:?}");
        }
        assert!(ItemId::parse(&"x".repeat(201)).is_err());
        assert!(serde_json::from_str::<ItemId>("\"\"").is_err());
        assert_eq!(
            serde_json::to_string(&ItemId::parse("a").unwrap()).unwrap(),
            "\"a\""
        );
    }

    #[test]
    fn a_target_slug_is_lowercase_letters_digits_and_hyphens() {
        assert_eq!(TargetSlug::parse("midterm-1").unwrap(), "midterm-1");
        assert_eq!(TargetSlug::parse(" Midterm-1 ").unwrap(), "midterm-1");
        for bad in ["", "-x", "_x", "a b", "a/b", "../x", ".x"] {
            assert!(TargetSlug::parse(bad).is_err(), "{bad:?}");
        }
        assert!(TargetSlug::parse(&"x".repeat(41)).is_err());
    }

    #[test]
    fn a_receipt_is_only_what_compute_gives_out() {
        let made = ComputeReceipt::new().unwrap();
        assert_eq!(ComputeReceipt::parse(made.as_str()).unwrap(), made);
        for bad in [
            "",
            "cmp_",
            "cmp_xyz",
            "cmp_0123456789abcdeg",
            "0123456789abcdef",
        ] {
            assert!(ComputeReceipt::parse(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn a_turn_id_begins_with_t() {
        assert!(TurnId::new().unwrap().starts_with("t-"));
        assert!(TurnId::parse("t1").is_ok());
        assert!(TurnId::parse("e-1").is_err());
        assert!(TurnId::parse("t 1").is_err());
    }

    #[test]
    fn an_id_is_a_plain_string_in_a_tool_schema() {
        let schema = schemars::schema_for!(Vec<ItemId>);
        assert_eq!(
            serde_json::to_value(&schema).unwrap()["items"],
            serde_json::json!({"type": "string"})
        );
    }
}
