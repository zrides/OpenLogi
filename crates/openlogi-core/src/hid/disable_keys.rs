//! HID++ Disable Keys (`0x4521`) values shared by config and IPC.

use serde::{Deserialize, Deserializer, Serialize, Serializer, de};

/// One fixed key modeled by HID++ Disable Keys (`0x4521`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DisableKey {
    /// Caps Lock.
    CapsLock,
    /// Num Lock.
    NumLock,
    /// Scroll Lock.
    ScrollLock,
    /// Insert.
    Insert,
    /// Windows / Start.
    Windows,
}

impl DisableKey {
    /// Every modeled key in firmware-bit order.
    pub const ALL: [Self; 5] = [
        Self::CapsLock,
        Self::NumLock,
        Self::ScrollLock,
        Self::Insert,
        Self::Windows,
    ];

    const fn bit(self) -> u8 {
        match self {
            Self::CapsLock => 1 << 0,
            Self::NumLock => 1 << 1,
            Self::ScrollLock => 1 << 2,
            Self::Insert => 1 << 3,
            Self::Windows => 1 << 4,
        }
    }
}

/// A compact set of [`DisableKey`] values.
///
/// Human-readable formats use a list of snake-case key names. Binary formats
/// retain the complete firmware byte, including reserved bits, so a newer
/// device cannot lose state merely by crossing the agent IPC boundary.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct DisableKeySet(u8);

impl DisableKeySet {
    /// No disabled or supported keys.
    pub const EMPTY: Self = Self(0);
    /// Mask of every key this OpenLogi build understands.
    pub const KNOWN_MASK: u8 = 0x1f;

    /// Retain every bit from a firmware response.
    #[must_use]
    pub const fn from_bits_retain(bits: u8) -> Self {
        Self(bits)
    }

    /// Raw HID++ bit mask.
    #[must_use]
    pub const fn bits(self) -> u8 {
        self.0
    }

    /// Keep only keys understood by this build.
    #[must_use]
    pub const fn known(self) -> Self {
        Self(self.0 & Self::KNOWN_MASK)
    }

    /// Whether `key` belongs to the set.
    #[must_use]
    pub const fn contains(self, key: DisableKey) -> bool {
        self.0 & key.bit() != 0
    }

    /// Return a copy with `key` inserted or removed.
    #[must_use]
    pub const fn with(self, key: DisableKey, present: bool) -> Self {
        if present {
            Self(self.0 | key.bit())
        } else {
            Self(self.0 & !key.bit())
        }
    }

    /// Whether no known or reserved bits are set.
    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// Whether every modeled key in `self` is supported by `other`.
    #[must_use]
    pub const fn is_known_subset_of(self, other: Self) -> bool {
        self.known().0 & !other.known().0 == 0
    }

    /// Modeled keys present in the set, in firmware-bit order.
    pub fn iter(self) -> impl Iterator<Item = DisableKey> {
        DisableKey::ALL
            .into_iter()
            .filter(move |key| self.contains(*key))
    }
}

impl Serialize for DisableKeySet {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        if serializer.is_human_readable() {
            self.known()
                .iter()
                .collect::<Vec<_>>()
                .serialize(serializer)
        } else {
            serializer.serialize_u8(self.0)
        }
    }
}

impl<'de> Deserialize<'de> for DisableKeySet {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        if !deserializer.is_human_readable() {
            return Ok(Self(u8::deserialize(deserializer)?));
        }

        let mut set = Self::EMPTY;
        for key in Vec::<DisableKey>::deserialize(deserializer)? {
            if set.contains(key) {
                return Err(de::Error::custom(format_args!(
                    "duplicate Disable Keys entry: {key:?}"
                )));
            }
            set = set.with(key, true);
        }
        Ok(set)
    }
}

/// Live Disable Keys state returned by the agent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct DisableKeysInfo {
    /// Keys firmware allows software to disable.
    pub supported: DisableKeySet,
    /// Keys currently disabled by firmware.
    pub disabled: DisableKeySet,
}

#[cfg(test)]
mod tests {
    use super::{DisableKey, DisableKeySet};

    #[test]
    fn human_readable_form_is_a_named_list() -> Result<(), Box<dyn std::error::Error>> {
        let set = DisableKeySet::EMPTY
            .with(DisableKey::CapsLock, true)
            .with(DisableKey::Insert, true);
        let encoded = toml::to_string(&toml::Table::from_iter([(
            "disable_keys".to_string(),
            toml::Value::try_from(set)?,
        )]))?;
        assert!(encoded.contains("disable_keys = [\"caps_lock\", \"insert\"]"));
        Ok(())
    }

    #[test]
    fn duplicate_human_entries_are_rejected() {
        let error = toml::from_str::<toml::Table>("disable_keys = [\"caps_lock\", \"caps_lock\"]")
            .expect("generic TOML is valid");
        let value = error.get("disable_keys").expect("field exists").clone();
        let _error = value
            .try_into::<DisableKeySet>()
            .expect_err("duplicate key names must be rejected");
    }
}
