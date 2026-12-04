//! Theme colors: `#rgb`, `#rgba`, `#rrggbb` or `#rrggbbaa` hex strings.

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::fmt;
use std::str::FromStr;

/// An sRGB color with alpha, 8 bits per channel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Color {
    /// Red.
    pub r: u8,
    /// Green.
    pub g: u8,
    /// Blue.
    pub b: u8,
    /// Alpha (255 = opaque).
    pub a: u8,
}

impl Color {
    /// An opaque color.
    #[must_use]
    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b, a: 255 }
    }

    /// The color as `0xRRGGBBAA`.
    #[must_use]
    pub const fn to_rgba_u32(self) -> u32 {
        u32::from_be_bytes([self.r, self.g, self.b, self.a])
    }
}

/// Error for a string that is not a supported hex color.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InvalidColor;

impl fmt::Display for InvalidColor {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("expected #rgb, #rgba, #rrggbb or #rrggbbaa")
    }
}

impl std::error::Error for InvalidColor {}

impl FromStr for Color {
    type Err = InvalidColor;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let hex = s.trim().strip_prefix('#').ok_or(InvalidColor)?;
        if !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(InvalidColor);
        }
        let nibble = |i: usize| u8::from_str_radix(&hex[i..=i], 16).map_err(|_| InvalidColor);
        let byte = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16).map_err(|_| InvalidColor);
        match hex.len() {
            3 | 4 => {
                let a = if hex.len() == 4 { nibble(3)? * 17 } else { 255 };
                Ok(Self {
                    r: nibble(0)? * 17,
                    g: nibble(1)? * 17,
                    b: nibble(2)? * 17,
                    a,
                })
            }
            6 | 8 => {
                let a = if hex.len() == 8 { byte(6)? } else { 255 };
                Ok(Self {
                    r: byte(0)?,
                    g: byte(2)?,
                    b: byte(4)?,
                    a,
                })
            }
            _ => Err(InvalidColor),
        }
    }
}

impl fmt::Display for Color {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "#{:02x}{:02x}{:02x}", self.r, self.g, self.b)?;
        if self.a != 255 {
            write!(f, "{:02x}", self.a)?;
        }
        Ok(())
    }
}

impl Serialize for Color {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Color {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let s = String::deserialize(deserializer)?;
        s.parse().map_err(serde::de::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_hex_forms() {
        assert_eq!("#fff".parse(), Ok(Color::rgb(255, 255, 255)));
        assert_eq!("#4183c4".parse(), Ok(Color::rgb(0x41, 0x83, 0xc4)));
        assert_eq!(
            "#00000080".parse(),
            Ok(Color {
                r: 0,
                g: 0,
                b: 0,
                a: 0x80
            })
        );
        assert_eq!("#f008".parse::<Color>().map(|c| c.a), Ok(0x88));
        for bad in ["fff", "#ff", "#ggg", "#12345", "red", "#ff00ff00ff", "#ä12"] {
            assert_eq!(bad.parse::<Color>(), Err(InvalidColor), "{bad}");
        }
    }

    #[test]
    fn round_trips() {
        for s in ["#4183c4", "#00000080"] {
            assert_eq!(s.parse::<Color>().map(|c| c.to_string()).as_deref(), Ok(s));
        }
        assert_eq!(Color::rgb(1, 2, 3).to_rgba_u32(), 0x0102_03ff);
    }
}
