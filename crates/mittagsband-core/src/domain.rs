//! Shared record types and bounded, exact rational scores.
use anyhow::{Context, Result, bail};
use num_bigint::BigInt;
use num_rational::BigRational;
use num_traits::Zero;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
#[path = "domain_json.rs"]
mod json;
use JsonValue as Value;
pub use json::*;
use std::{collections::BTreeMap, fmt};

/// Size limit of all JSON files.
pub const MAX_JSON_BYTES: usize = 32 << 20;
pub const OBJECTIVE_POLICY: &str = "coverage-history-score-v2";
fn digits(text: &str, radix: u32, prefix: bool) -> Result<BigInt> {
    let chars: Vec<_> = text.chars().collect();
    let mut count = 0;
    for (i, c) in chars.iter().enumerate() {
        if *c == '_' {
            if !(i == 0 && prefix) && (i == 0 || chars[i - 1].to_digit(radix).is_none()) {
                bail!("ungültige rationale Zahl")
            }
            if chars.get(i + 1).and_then(|c| c.to_digit(radix)).is_none() {
                bail!("ungültige rationale Zahl")
            }
        } else if c.is_digit(radix) {
            count += 1
        } else {
            bail!("ungültige rationale Zahl")
        }
    }
    if count == 0 {
        bail!("ungültige rationale Zahl")
    }
    BigInt::parse_bytes(text.replace('_', "").as_bytes(), radix).context("ungültige rationale Zahl")
}
fn number_parts(text: &str, octal_zero: bool) -> (bool, u32, &str, bool) {
    let (negative, text) = if let Some(s) = text.strip_prefix('-') {
        (true, s)
    } else {
        (false, text.strip_prefix('+').unwrap_or(text))
    };
    let (radix, body, prefix) = if text.starts_with("0x") || text.starts_with("0X") {
        (16, &text[2..], true)
    } else if text.starts_with("0b") || text.starts_with("0B") {
        (2, &text[2..], true)
    } else if text.starts_with("0o") || text.starts_with("0O") {
        (8, &text[2..], true)
    } else if octal_zero && text.len() > 1 && text.starts_with('0') {
        (8, &text[1..], true)
    } else {
        (10, text, false)
    };
    (negative, radix, body, prefix)
}
fn integer(text: &str) -> Result<BigInt> {
    let (negative, radix, body, prefix) = number_parts(text, true);
    let n = digits(body, radix, prefix)?;
    Ok(if negative { -n } else { n })
}
/// Bounds input before expanding scientific notation to protect import work/storage.
pub fn parse_number(text: &str) -> Result<BigRational> {
    if text.is_empty() || text.len() > 1024 {
        bail!("Zahl muss zwischen 1 und 1024 Zeichen enthalten")
    }
    if text.trim() != text {
        bail!("ungültige rationale Zahl")
    }
    let r = if let Some((a, b)) = text.split_once('/') {
        if b.starts_with(['+', '-']) {
            bail!("ungültige rationale Zahl")
        }
        let numerator = integer(a)?;
        let denominator = integer(b)?;
        if denominator.is_zero() {
            bail!("ungültige rationale Zahl")
        }
        BigRational::new(numerator, denominator)
    } else {
        let unsigned = text.trim_start_matches(['+', '-']);
        let hex = unsigned.starts_with("0x") || unsigned.starts_with("0X");
        let ei = text.rfind(|c| {
            if hex {
                c == 'p' || c == 'P'
            } else {
                matches!(c, 'e' | 'E' | 'p' | 'P')
            }
        });
        let (mantissa, exponent, binary) = if let Some(i) = ei {
            let exp_text = &text[i + 1..];
            let exp_digits = exp_text.strip_prefix(['+', '-']).unwrap_or(exp_text);
            digits(exp_digits, 10, false)?;
            let exponent = exp_text
                .replace('_', "")
                .parse::<i32>()
                .ok()
                .filter(|e| (-256..=256).contains(e))
                .context("Zahlenexponent muss zwischen -256 und 256 liegen")?;
            (
                &text[..i],
                exponent,
                matches!(text.as_bytes()[i], b'p' | b'P'),
            )
        } else {
            (text, 0, false)
        };
        let (negative, radix, body, prefix) = number_parts(mantissa, false);
        let mut r = if let Some((left, right)) = body.split_once('.') {
            if right.contains('.') || left.ends_with('_') || right.starts_with('_') {
                bail!("ungültige rationale Zahl")
            }
            let n = digits(&format!("{left}{right}"), radix, prefix)?;
            let count = right.chars().filter(|c| *c != '_').count();
            BigRational::new(n, BigInt::from(radix).pow(count as u32))
        } else {
            BigRational::from_integer(digits(body, radix, prefix)?)
        };
        if negative {
            r = -r;
        }
        let factor = BigInt::from(if binary { 2 } else { 10 }).pow(exponent.unsigned_abs());
        if exponent >= 0 {
            r *= factor
        } else {
            r /= factor
        };
        r
    };
    if r.numer().bits() > 2048 || r.denom().bits() > 2048 || r.to_string().len() > 1024 {
        bail!("rationale Zahl überschreitet die maximale Genauigkeit")
    }
    Ok(r)
}
#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Score(pub String);
impl Score {
    pub fn new(text: &str) -> Result<Self> {
        Ok(Self(parse_number(text)?.to_string()))
    }
    /// Returns an independent exact value. The score must have been validated.
    pub fn rat(&self) -> BigRational {
        self.try_rat().expect("valid Score")
    }
    /// Checks direct programmatic construction without panicking.
    pub fn try_rat(&self) -> Result<BigRational> {
        parse_number(&self.0)
    }
    pub fn from_rat(value: &BigRational) -> Self {
        Self(value.to_string())
    }
}
impl fmt::Display for Score {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}
impl Serialize for Score {
    fn serialize<S: Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
        parse_number(&self.0).map_err(serde::ser::Error::custom)?;
        s.serialize_str(&self.0)
    }
}
impl<'de> Deserialize<'de> for Score {
    fn deserialize<D: Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
        let v = serde_json::Value::deserialize(d)?;
        let text = match v {
            serde_json::Value::String(s) => s,
            serde_json::Value::Number(n) => n.to_string(),
            _ => return Err(serde::de::Error::custom("ungültiger Score")),
        };
        Self::new(&text).map_err(serde::de::Error::custom)
    }
}
fn null_default<'de, D, T>(d: D) -> std::result::Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de> + Default,
{
    Ok(Option::<T>::deserialize(d)?.unwrap_or_default())
}
/// Text whose surrounding whitespace is never meaningful; null is empty.
pub(crate) fn deserialize_trimmed<'de, D: Deserializer<'de>>(
    d: D,
) -> std::result::Result<String, D::Error> {
    Ok(null_default::<D, String>(d)?.trim().into())
}
pub(crate) fn deserialize_exact_value<'de, D: Deserializer<'de>>(
    d: D,
) -> std::result::Result<Value, D::Error> {
    let raw = Box::<serde_json::value::RawValue>::deserialize(d)?;
    parse_json_value(raw.get()).map_err(serde::de::Error::custom)
}
pub(crate) fn deserialize_attributes<'de, D: Deserializer<'de>>(
    d: D,
) -> std::result::Result<Attributes, D::Error> {
    let mut value = deserialize_exact_value(d)?;
    if value.is_null() {
        return Ok(BTreeMap::new());
    }
    value
        .as_object_mut()
        .map(std::mem::take)
        .ok_or_else(|| serde::de::Error::custom("Attribute müssen ein JSON-Objekt sein"))
}

pub type Attributes = BTreeMap<String, Value>;
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Course {
    #[serde(deserialize_with = "null_default")]
    pub id: String,
    #[serde(deserialize_with = "null_default")]
    pub name: String,
    /// Always written: an import keeps the stored value if the field is missing.
    #[serde(deserialize_with = "null_default")]
    pub leader: String,
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct CourseAlias {
    #[serde(deserialize_with = "null_default")]
    pub id: String,
    #[serde(deserialize_with = "null_default")]
    pub course_id: String,
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Day {
    #[serde(deserialize_with = "null_default")]
    pub id: String,
    #[serde(deserialize_with = "null_default")]
    pub period_id: String,
    #[serde(deserialize_with = "null_default")]
    pub weekday: i64,
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Offer {
    #[serde(deserialize_with = "null_default")]
    pub id: String,
    #[serde(deserialize_with = "null_default")]
    pub day_id: String,
    #[serde(deserialize_with = "null_default")]
    pub course_id: String,
    /// Always written, like [`Course::leader`].
    #[serde(deserialize_with = "null_default")]
    pub variant: String,
}
/// Results have the state of the run of their period.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Allocation {
    pub student_id: String,
    pub day_id: String,
    pub offer_id: String,
    pub priority: Option<i64>,
    pub score: Score,
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PeriodResult {
    pub student_id: String,
    pub period_id: String,
    pub score: Score,
}
/// Evidence of the calculation. `result_state` is `stale` once its input has changed.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AllocationRun {
    pub objective_policy: String,
    pub period_id: String,
    pub result_state: String,
    pub max_wishes: i64,
    pub scores: Vec<Score>,
    pub status: String,
    pub timed_out: bool,
    pub proven_stages: Vec<i64>,
    pub stage_statuses: Vec<String>,
    pub value: AllocationValue,
    pub history: Vec<AllocationHistory>,
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AllocationValue {
    pub students_without_fulfilled_wish: i64,
    pub total_score: Score,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub weighted_fairness: String,
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AllocationHistory {
    pub student_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mean: Option<Score>,
    pub weight: String,
}
pub fn key(parts: &[&str]) -> String {
    serde_json::to_string(parts).expect("string list serializes")
}
pub fn id_valid(id: &str) -> bool {
    !id.is_empty() && id.trim() == id && !id.contains('\0')
}
pub fn canonical_json<T: Serialize + ?Sized>(v: &T) -> Result<String> {
    v.serialize(FiniteNumbers)
        .context("JSON-Datensatz kodieren")?;
    let text = serde_json::to_string(v).context("JSON-Datensatz kodieren")?;
    let x = parse_json_value(&text).context("JSON-Datensatz normalisieren")?;
    Ok(serde_json::to_string(&x)?)
}
pub fn canonical<T: Serialize + ?Sized>(v: &T) -> String {
    canonical_json(v).unwrap_or_default()
}
pub fn equal<A: Serialize + ?Sized, B: Serialize + ?Sized>(a: &A, b: &B) -> bool {
    match (canonical_json(a), canonical_json(b)) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn score_roundtrip() {
        for (input, want) in [
            ("1", "1"),
            ("0.5", "1/2"),
            ("0.75", "3/4"),
            (r#""1/3""#, "1/3"),
            (r#""2/6""#, "1/3"),
            ("5e-1", "1/2"),
            (
                "0.1234567890123456789",
                "1234567890123456789/10000000000000000000",
            ),
            ("0", "0"),
        ] {
            let s: Score = serde_json::from_str(input).unwrap();
            assert_eq!(s.0, want);
            assert_eq!(serde_json::to_string(&s).unwrap(), format!("\"{want}\""));
        }
    }
    #[test]
    fn reject_invalid_scores() {
        for input in [
            "null",
            "true",
            "{}",
            r#""""#,
            r#""invalid""#,
            r#""1/0""#,
            r#""1e-1000000""#,
            r#""0x1p1000000""#,
            r#""1e1_000_000""#,
            r#""1e99999999999999999999""#,
        ] {
            assert!(serde_json::from_str::<Score>(input).is_err(), "{input}");
        }
        assert!(parse_number(&"9".repeat(700)).is_err());
        assert!(parse_number(&"9".repeat(1025)).is_err());
        assert!(serde_json::to_string(&Score("invalid".into())).is_err());
    }
    #[test]
    fn number_limits() {
        for s in ["1e-256", "1e256", "0x1p-256", "0xdead", "1/3", "5e-1"] {
            assert!(parse_number(s).is_ok(), "{s}");
        }
        for s in ["1e-257", "1e257", "0x1p257"] {
            assert!(parse_number(s).is_err());
        }
    }
    #[test]
    fn go_number_spellings() {
        for (text, want) in [
            ("0b1.1", "3/2"),
            ("0o7.4", "15/2"),
            ("0x1.fp2", "31/4"),
            ("010/02", "4"),
            ("010", "10"),
            ("1_000.5", "2001/2"),
            ("0x_1p-1", "1/2"),
            (".5", "1/2"),
            ("1.", "1"),
            ("1p-1", "1/2"),
        ] {
            assert_eq!(Score::new(text).unwrap().0, want, "{text}");
        }
        for text in [
            "1/-2", "1/+2", "1__0", "1_", "_1", "1e_1", "1e1_", "1._1", "1_.0", "--1", "0x", ".",
        ] {
            assert!(parse_number(text).is_err(), "{text}");
        }
    }
    #[test]
    fn dynamic_number_spellings_survive_all_boundaries() {
        #[derive(Debug, PartialEq, Serialize, Deserialize)]
        struct Record {
            #[serde(deserialize_with = "deserialize_attributes")]
            attributes: Attributes,
            #[serde(deserialize_with = "deserialize_exact_value")]
            value: Value,
        }
        let raw = r#"{"attributes":{"negative_zero":-0,"nested":[5e0,5E+00,0.00,1e-1000000]},"value":{"n":5e0}}"#;
        let d: Record = serde_json::from_str(raw).unwrap();
        assert_eq!(d.attributes["negative_zero"].to_string(), "-0");
        assert_eq!(
            d.attributes["nested"].to_string(),
            "[5e0,5E+00,0.00,1e-1000000]"
        );
        assert_eq!(canonical(&d.value), r#"{"n":5e0}"#);
        assert!(!equal(
            &parse_json_value("5e0").unwrap(),
            &parse_json_value("5e+0").unwrap()
        ));
        let text = serde_json::to_string(&d).unwrap();
        let restored: Record = serde_json::from_str(&text).unwrap();
        assert_eq!(d, restored);
        let through_value: Record = from_json_value(&parse_json_value(&text).unwrap()).unwrap();
        assert_eq!(d, through_value);
        for invalid in ["1e", "00", "+1", "NaN", "{} {}"] {
            assert!(parse_json_value(invalid).is_err())
        }
    }
    #[test]
    fn dynamic_json_depth_is_bounded() {
        let text = format!("{}0{}", "[".repeat(10_001), "]".repeat(10_001));
        assert!(parse_json_value(&text).is_err());
    }
    #[test]
    fn canonical_rejects_nonfinite_values() {
        for value in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            assert!(canonical_json(&value).is_err());
            assert!(!equal(&value, &value));
            assert!(!equal(&value, &None::<()>));
            assert!(canonical_json(&vec![value]).is_err());
            assert!(canonical_json(&BTreeMap::from([("nested", value)])).is_err());
        }
        assert_eq!(canonical(&None::<()>), "null");
    }
    #[test]
    fn direct_invalid_scores_do_not_panic_at_validation() {
        let bad = Score("invalid".into());
        assert!(bad.try_rat().is_err());
        let mut d = crate::validation::tests::sample();
        d.periods[0].scores[0] = bad;
        assert!(crate::model::validate(&crate::context::Context::background(), &d).is_err());
    }
    #[test]
    fn identifiers_and_keys() {
        for s in ["student-1", "Schüler-ä"] {
            assert!(id_valid(s));
        }
        for s in ["", " student-1", "student-1\n", "student\x001"] {
            assert!(!id_valid(s));
        }
        assert_ne!(key(&["a|b", "c"]), key(&["a", "b|c"]));
    }
    #[test]
    fn exact_attributes() {
        let a: Value = serde_json::from_str(
            r#"{ "nested":{"b":2,"a":1},"member":true,"number":9007199254740993}"#,
        )
        .unwrap();
        let b: Value = serde_json::from_str(
            r#"{"number":9007199254740993,"member":true,"nested":{"a":1,"b":2}}"#,
        )
        .unwrap();
        assert!(equal(&a, &b));
        assert!(!equal(&vec![1, 2], &vec![2, 1]));
    }
}

/// Serde's JSON serializer writes non-finite floats as null; canonical equality
/// must reject them rather than equating a failed numeric value with JSON null.
struct FiniteNumbers;
macro_rules! primitive_number_check {
 ($($name:ident:$ty:ty),* $(,)?) => {$ (fn $name(self,_:$ty)->std::result::Result<(),Self::Error>{Ok(())})*};
}
impl Serializer for FiniteNumbers {
    type Ok = ();
    type Error = serde_json::Error;
    type SerializeSeq = Self;
    type SerializeTuple = Self;
    type SerializeTupleStruct = Self;
    type SerializeTupleVariant = Self;
    type SerializeMap = Self;
    type SerializeStruct = Self;
    type SerializeStructVariant = Self;
    primitive_number_check!(serialize_bool:bool,serialize_i8:i8,serialize_i16:i16,serialize_i32:i32,serialize_i64:i64,serialize_i128:i128,serialize_u8:u8,serialize_u16:u16,serialize_u32:u32,serialize_u64:u64,serialize_u128:u128,serialize_char:char);
    fn serialize_f32(self, v: f32) -> std::result::Result<(), Self::Error> {
        self.serialize_f64(v as f64)
    }
    fn serialize_f64(self, v: f64) -> std::result::Result<(), Self::Error> {
        if v.is_finite() {
            Ok(())
        } else {
            Err(serde::ser::Error::custom("nichtendlicher JSON-Zahlenwert"))
        }
    }
    fn serialize_str(self, _: &str) -> std::result::Result<(), Self::Error> {
        Ok(())
    }
    fn serialize_bytes(self, _: &[u8]) -> std::result::Result<(), Self::Error> {
        Ok(())
    }
    fn serialize_none(self) -> std::result::Result<(), Self::Error> {
        Ok(())
    }
    fn serialize_some<T: Serialize + ?Sized>(self, v: &T) -> std::result::Result<(), Self::Error> {
        v.serialize(self)
    }
    fn serialize_unit(self) -> std::result::Result<(), Self::Error> {
        Ok(())
    }
    fn serialize_unit_struct(self, _: &'static str) -> std::result::Result<(), Self::Error> {
        Ok(())
    }
    fn serialize_unit_variant(
        self,
        _: &'static str,
        _: u32,
        _: &'static str,
    ) -> std::result::Result<(), Self::Error> {
        Ok(())
    }
    fn serialize_newtype_struct<T: Serialize + ?Sized>(
        self,
        _: &'static str,
        v: &T,
    ) -> std::result::Result<(), Self::Error> {
        v.serialize(self)
    }
    fn serialize_newtype_variant<T: Serialize + ?Sized>(
        self,
        _: &'static str,
        _: u32,
        _: &'static str,
        v: &T,
    ) -> std::result::Result<(), Self::Error> {
        v.serialize(self)
    }
    fn serialize_seq(self, _: Option<usize>) -> std::result::Result<Self, Self::Error> {
        Ok(self)
    }
    fn serialize_tuple(self, _: usize) -> std::result::Result<Self, Self::Error> {
        Ok(self)
    }
    fn serialize_tuple_struct(
        self,
        _: &'static str,
        _: usize,
    ) -> std::result::Result<Self, Self::Error> {
        Ok(self)
    }
    fn serialize_tuple_variant(
        self,
        _: &'static str,
        _: u32,
        _: &'static str,
        _: usize,
    ) -> std::result::Result<Self, Self::Error> {
        Ok(self)
    }
    fn serialize_map(self, _: Option<usize>) -> std::result::Result<Self, Self::Error> {
        Ok(self)
    }
    fn serialize_struct(self, _: &'static str, _: usize) -> std::result::Result<Self, Self::Error> {
        Ok(self)
    }
    fn serialize_struct_variant(
        self,
        _: &'static str,
        _: u32,
        _: &'static str,
        _: usize,
    ) -> std::result::Result<Self, Self::Error> {
        Ok(self)
    }
}
macro_rules! compound_check {
 ($trait:ident,$method:ident $(,$key:ident:$kt:ty)?) => {impl serde::ser::$trait for FiniteNumbers{type Ok=();type Error=serde_json::Error;fn $method<T:Serialize+?Sized>(&mut self,$($key:$kt,)?v:&T)->std::result::Result<(),Self::Error>{$ (let _=$key;)?v.serialize(FiniteNumbers)}fn end(self)->std::result::Result<(),Self::Error>{Ok(())}}};
}
compound_check!(SerializeSeq, serialize_element);
compound_check!(SerializeTuple, serialize_element);
compound_check!(SerializeTupleStruct, serialize_field);
compound_check!(SerializeTupleVariant, serialize_field);
compound_check!(SerializeStruct,serialize_field,key:&'static str);
compound_check!(SerializeStructVariant,serialize_field,key:&'static str);
impl serde::ser::SerializeMap for FiniteNumbers {
    type Ok = ();
    type Error = serde_json::Error;
    fn serialize_key<T: Serialize + ?Sized>(
        &mut self,
        k: &T,
    ) -> std::result::Result<(), Self::Error> {
        k.serialize(FiniteNumbers)
    }
    fn serialize_value<T: Serialize + ?Sized>(
        &mut self,
        v: &T,
    ) -> std::result::Result<(), Self::Error> {
        v.serialize(FiniteNumbers)
    }
    fn end(self) -> std::result::Result<(), Self::Error> {
        Ok(())
    }
}
