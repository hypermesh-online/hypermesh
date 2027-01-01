// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! An amount of money, and an amount of goods.

use std::fmt;
use std::str::FromStr;

use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};

const LARGEST: Decimal = Decimal::from_parts(0xA4C6_8000, 0x0003_8D7E, 0, false, 0); // 10^15
const MOST_DECIMALS: u32 = 12;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum NotAnAmount {
    #[error("'{0}' is not a number and a currency, like 12.50 EUR")]
    Money(String),
    #[error("'{0}' is not a number and a unit, like 10 g")]
    Goods(String),
    #[error("{0} is not above zero and below 10^15 with 12 decimals at most")]
    Number(Decimal),
    #[error("'{0}' is not a currency: 3 to 10 capital letters and digits, like EUR")]
    Currency(String),
    #[error("'{0}' is not a unit: 1 to 16 small letters and digits, like g or piece")]
    Unit(String),
}

/// Money: more than none, in one currency.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "Stated")]
pub struct Amount {
    value: Decimal,
    currency: String,
}

/// An amount as others state it.
#[derive(Deserialize)]
struct Stated {
    value: Decimal,
    currency: String,
}

impl Amount {
    pub fn new(value: Decimal, currency: &str) -> Result<Self, NotAnAmount> {
        let letters = |c: char| c.is_ascii_uppercase() || c.is_ascii_digit();
        if !(3..=10).contains(&currency.len()) || !currency.chars().all(letters) {
            return Err(NotAnAmount::Currency(currency.to_string()));
        }
        Ok(Self {
            value: sensible(value)?,
            currency: currency.to_string(),
        })
    }

    pub fn value(&self) -> Decimal {
        self.value
    }

    pub fn currency(&self) -> &str {
        &self.currency
    }
}

impl TryFrom<Stated> for Amount {
    type Error = NotAnAmount;

    fn try_from(stated: Stated) -> Result<Self, NotAnAmount> {
        Self::new(stated.value, &stated.currency)
    }
}

impl fmt::Display for Amount {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} {}", self.value, self.currency)
    }
}

impl FromStr for Amount {
    type Err = NotAnAmount;

    /// Read `12.50 EUR`, `12.50EUR` or `12.50 eur`.
    fn from_str(text: &str) -> Result<Self, NotAnAmount> {
        let (value, currency) =
            number_and_word(text).ok_or_else(|| NotAnAmount::Money(text.to_string()))?;
        Self::new(value, &currency.to_ascii_uppercase())
    }
}

/// How much of something: more than none, in one unit.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "Measured")]
pub struct Quantity {
    value: Decimal,
    unit: String,
}

/// A quantity as others state it.
#[derive(Deserialize)]
struct Measured {
    value: Decimal,
    unit: String,
}

impl Quantity {
    pub fn new(value: Decimal, unit: &str) -> Result<Self, NotAnAmount> {
        let letters = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit();
        if !(1..=16).contains(&unit.len()) || !unit.chars().all(letters) {
            return Err(NotAnAmount::Unit(unit.to_string()));
        }
        Ok(Self {
            value: sensible(value)?,
            unit: unit.to_string(),
        })
    }

    pub fn value(&self) -> Decimal {
        self.value
    }

    pub fn unit(&self) -> &str {
        &self.unit
    }
}

impl TryFrom<Measured> for Quantity {
    type Error = NotAnAmount;

    fn try_from(stated: Measured) -> Result<Self, NotAnAmount> {
        Self::new(stated.value, &stated.unit)
    }
}

impl fmt::Display for Quantity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} {}", self.value, self.unit)
    }
}

impl FromStr for Quantity {
    type Err = NotAnAmount;

    /// Read `10 g`, `10g` or `1 piece`.
    fn from_str(text: &str) -> Result<Self, NotAnAmount> {
        let (value, unit) =
            number_and_word(text).ok_or_else(|| NotAnAmount::Goods(text.to_string()))?;
        Self::new(value, &unit.to_ascii_lowercase())
    }
}

/// Neither nothing, nor so much or so finely divided that a sum could overflow.
fn sensible(value: Decimal) -> Result<Decimal, NotAnAmount> {
    let value = value.normalize();
    if value <= Decimal::ZERO || value >= LARGEST || value.scale() > MOST_DECIMALS {
        return Err(NotAnAmount::Number(value));
    }
    Ok(value)
}

fn number_and_word(text: &str) -> Option<(Decimal, &str)> {
    let text = text.trim();
    let word = text.find(|c: char| c.is_ascii_alphabetic())?;
    let (number, word) = text.split_at(word);
    Some((Decimal::from_str_exact(number.trim()).ok()?, word))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_amount_is_read_as_people_write_it() {
        for text in ["12.50 EUR", "12.5EUR", " 12.500 eur "] {
            let amount: Amount = text.parse().expect("test: an amount");
            assert_eq!(amount.to_string(), "12.5 EUR", "{text}");
        }
        let grams: Quantity = "10g".parse().expect("test: a quantity");
        assert_eq!((grams.value(), grams.unit()), (Decimal::TEN, "g"));
    }

    #[test]
    fn what_cannot_be_an_amount_is_refused() {
        let wrong = [
            "",
            "EUR",
            "12",
            "0 EUR",
            "-1 EUR",
            "1 E",
            "1,5 EUR",
            "1e5 EUR",
            "1 EUR EUR",
            "1000000000000000 EUR",
            "0.0000000000001 EUR",
        ];
        for text in wrong {
            assert!(text.parse::<Amount>().is_err(), "{text}");
        }
        assert!("999999999999999 EUR".parse::<Amount>().is_ok());
        assert!("1 G/m".parse::<Quantity>().is_err());
    }

    /// What a peer or a provider states is held to the same rules.
    #[test]
    fn so_is_what_others_state() {
        let read = |json| serde_json::from_str::<Amount>(json);
        let good = read(r#"{"value":"900","currency":"EUR"}"#).expect("test: an amount");
        let written = serde_json::to_string(&good).expect("test: write");
        assert_eq!(written, r#"{"value":"900","currency":"EUR"}"#);
        assert!(read(r#"{"value":"-900","currency":"EUR"}"#).is_err());
        assert!(read(r#"{"value":"900","currency":"euro"}"#).is_err());
    }
}
