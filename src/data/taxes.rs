use std::fmt;

use serde::de::Error;
use serde::ser::SerializeMap;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::Value;

/// Additional taxes and retentions of a line, as SII code and amount in pesos.
///
/// It keeps the order the codes were added in, which is the order the XML lists them. It
/// serializes like the PHP array: an object keyed by code, or `[]` when empty.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Taxes(Vec<(u32, i64)>);

impl Taxes {
    /// Sets the amount of a code, keeping its position when it was already there.
    pub fn put(&mut self, code: u32, amount: i64) {
        match self.0.iter_mut().find(|(known, _)| *known == code) {
            Some(entry) => entry.1 = amount,
            None => self.0.push((code, amount)),
        }
    }

    /// Returns the code and amount pairs in insertion order.
    pub fn iter(&self) -> impl Iterator<Item = (u32, i64)> + '_ {
        self.0.iter().copied()
    }

    /// Returns whether there is no tax.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl FromIterator<(u32, i64)> for Taxes {
    /// Collects pairs; a repeated code keeps its last amount.
    fn from_iter<I: IntoIterator<Item = (u32, i64)>>(pairs: I) -> Self {
        let mut taxes = Self::default();

        for (code, amount) in pairs {
            taxes.put(code, amount);
        }

        taxes
    }
}

impl fmt::Debug for Taxes {
    /// Writes the pairs as a map.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_map().entries(self.iter()).finish()
    }
}

impl Serialize for Taxes {
    /// Writes an object keyed by code, or an empty array.
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if self.is_empty() {
            return <[u8; 0]>::default().serialize(serializer);
        }

        let mut map = serializer.serialize_map(Some(self.0.len()))?;

        for (code, amount) in self.iter() {
            map.serialize_entry(&code.to_string(), &amount)?;
        }

        map.end()
    }
}

impl<'de> Deserialize<'de> for Taxes {
    /// Reads an object keyed by code, or a list whose positions are the codes, as PHP arrays do.
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let entries: Vec<(String, Value)> = match Value::deserialize(deserializer)? {
            Value::Null => Vec::new(),
            Value::Array(items) => items
                .into_iter()
                .enumerate()
                .map(|(index, amount)| (index.to_string(), amount))
                .collect(),
            Value::Object(entries) => entries.into_iter().collect(),
            _ => return Err(D::Error::custom("taxes must be an array or an object")),
        };

        entries
            .into_iter()
            .map(|(code, amount)| {
                let code = code.parse().map_err(D::Error::custom)?;
                let amount = amount
                    .as_i64()
                    .ok_or_else(|| D::Error::custom("tax amounts are whole pesos"))?;

                Ok((code, amount))
            })
            .collect()
    }
}
