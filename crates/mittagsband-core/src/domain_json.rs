//! JSON ownership with bounded input depth and heap-based tree operations.
use anyhow::{Context as _, Result, bail};
use serde::{Deserialize, Deserializer, Serialize, Serializer, de::DeserializeOwned};
use std::{
    collections::BTreeMap,
    fmt,
    ops::{Index, IndexMut},
};

pub const MAX_JSON_DEPTH: usize = 10_000;
/// SQLite rejects deeper values.
const MAX_STORED_DEPTH: usize = 1_000;
#[derive(Default)]
pub enum JsonValue {
    #[default]
    Null,
    Bool(bool),
    Number(serde_json::Number),
    String(String),
    Array(Vec<JsonValue>),
    Object(BTreeMap<String, JsonValue>),
}
impl JsonValue {
    pub fn is_null(&self) -> bool {
        matches!(self, Self::Null)
    }
    pub fn is_boolean(&self) -> bool {
        matches!(self, Self::Bool(_))
    }
    pub fn as_bool(&self) -> Option<bool> {
        if let Self::Bool(v) = self {
            Some(*v)
        } else {
            None
        }
    }
    pub fn as_str(&self) -> Option<&str> {
        if let Self::String(v) = self {
            Some(v)
        } else {
            None
        }
    }
    pub fn as_number(&self) -> Option<&serde_json::Number> {
        if let Self::Number(v) = self {
            Some(v)
        } else {
            None
        }
    }
    pub fn as_i64(&self) -> Option<i64> {
        self.as_number()?.as_i64()
    }
    pub fn as_array(&self) -> Option<&Vec<Self>> {
        if let Self::Array(v) = self {
            Some(v)
        } else {
            None
        }
    }
    pub fn as_array_mut(&mut self) -> Option<&mut Vec<Self>> {
        if let Self::Array(v) = self {
            Some(v)
        } else {
            None
        }
    }
    pub fn as_object(&self) -> Option<&BTreeMap<String, Self>> {
        if let Self::Object(v) = self {
            Some(v)
        } else {
            None
        }
    }
    pub fn as_object_mut(&mut self) -> Option<&mut BTreeMap<String, Self>> {
        if let Self::Object(v) = self {
            Some(v)
        } else {
            None
        }
    }
    fn drain_children(&mut self, pending: &mut Vec<Self>) {
        match self {
            Self::Array(v) => pending.append(v),
            Self::Object(v) => pending.extend(std::mem::take(v).into_values()),
            _ => {}
        }
    }
    /// Canonical JSON without recursive Serde calls; numbers retain their spelling.
    pub fn to_json_string(&self) -> Result<String> {
        enum Part<'a> {
            Value(&'a JsonValue),
            Byte(char),
            Key(&'a str),
        }
        let mut text = String::new();
        let mut todo = vec![Part::Value(self)];
        while let Some(part) = todo.pop() {
            match part {
                Part::Byte(b) => text.push(b),
                Part::Key(s) => text.push_str(&serde_json::to_string(s)?),
                Part::Value(v) => match v {
                    Self::Null => text.push_str("null"),
                    Self::Bool(v) => text.push_str(if *v { "true" } else { "false" }),
                    Self::Number(v) => text.push_str(&v.to_string()),
                    Self::String(s) => text.push_str(&serde_json::to_string(s)?),
                    Self::Array(v) => {
                        text.push('[');
                        todo.push(Part::Byte(']'));
                        for (i, v) in v.iter().enumerate().rev() {
                            todo.push(Part::Value(v));
                            if i > 0 {
                                todo.push(Part::Byte(','));
                            }
                        }
                    }
                    Self::Object(v) => {
                        text.push('{');
                        todo.push(Part::Byte('}'));
                        for (i, (key, value)) in v.iter().enumerate().rev() {
                            todo.push(Part::Value(value));
                            todo.push(Part::Byte(':'));
                            todo.push(Part::Key(key));
                            if i > 0 {
                                todo.push(Part::Byte(','));
                            }
                        }
                    }
                },
            }
        }
        Ok(text)
    }
}
impl Drop for JsonValue {
    fn drop(&mut self) {
        let mut pending = vec![];
        self.drain_children(&mut pending);
        while let Some(mut v) = pending.pop() {
            v.drain_children(&mut pending);
        }
    }
}
impl Clone for JsonValue {
    fn clone(&self) -> Self {
        enum Task<'a> {
            Value(&'a JsonValue),
            Array(usize),
            Object(Vec<String>),
        }
        let mut todo = vec![Task::Value(self)];
        let mut values = Vec::new();
        while let Some(task) = todo.pop() {
            match task {
                Task::Value(v) => match v {
                    Self::Null => values.push(Self::Null),
                    Self::Bool(v) => values.push(Self::Bool(*v)),
                    Self::Number(v) => values.push(Self::Number(v.clone())),
                    Self::String(v) => values.push(Self::String(v.clone())),
                    Self::Array(v) => {
                        todo.push(Task::Array(v.len()));
                        todo.extend(v.iter().rev().map(Task::Value));
                    }
                    Self::Object(v) => {
                        todo.push(Task::Object(v.keys().cloned().collect()));
                        todo.extend(v.values().rev().map(Task::Value));
                    }
                },
                Task::Array(n) => {
                    let children = values.split_off(values.len() - n);
                    values.push(Self::Array(children));
                }
                Task::Object(keys) => {
                    let children = values.split_off(values.len() - keys.len());
                    values.push(Self::Object(keys.into_iter().zip(children).collect()));
                }
            }
        }
        values.pop().expect("one cloned JSON root")
    }
}
impl PartialEq for JsonValue {
    fn eq(&self, other: &Self) -> bool {
        let mut pending = vec![(self, other)];
        while let Some((a, b)) = pending.pop() {
            match (a, b) {
                (Self::Null, Self::Null) => {}
                (Self::Bool(a), Self::Bool(b)) if a == b => {}
                (Self::Number(a), Self::Number(b)) if a == b => {}
                (Self::String(a), Self::String(b)) if a == b => {}
                (Self::Array(a), Self::Array(b)) if a.len() == b.len() => {
                    pending.extend(a.iter().zip(b))
                }
                (Self::Object(a), Self::Object(b)) if a.len() == b.len() => {
                    for ((ak, av), (bk, bv)) in a.iter().zip(b) {
                        if ak != bk {
                            return false;
                        }
                        pending.push((av, bv));
                    }
                }
                _ => return false,
            }
        }
        true
    }
}
impl Eq for JsonValue {}
impl fmt::Debug for JsonValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_json_string().map_err(|_| fmt::Error)?)
    }
}
impl fmt::Display for JsonValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(self, f)
    }
}
impl Serialize for JsonValue {
    fn serialize<S: Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
        let text = self.to_json_string().map_err(serde::ser::Error::custom)?;
        let raw =
            serde_json::value::RawValue::from_string(text).map_err(serde::ser::Error::custom)?;
        raw.serialize(s)
    }
}
impl<'de> Deserialize<'de> for JsonValue {
    fn deserialize<D: Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
        let raw = Box::<serde_json::value::RawValue>::deserialize(d)?;
        parse_json_value(raw.get()).map_err(serde::de::Error::custom)
    }
}

/// Counts containers in a complete document, including dataset/list wrappers.
/// Strings and escaped quotes never contribute to the nesting count.
pub fn validate_json_depth(text: &[u8]) -> Result<()> {
    let mut depth = 0usize;
    let mut string = false;
    let mut escape = false;
    for &b in text {
        if string {
            if escape {
                escape = false
            } else if b == b'\\' {
                escape = true
            } else if b == b'"' {
                string = false
            }
        } else {
            match b {
                b'"' => string = true,
                b'[' | b'{' => {
                    depth += 1;
                    if depth > MAX_JSON_DEPTH {
                        bail!(
                            "JSON-Verschachtelung überschreitet die maximale Tiefe von {MAX_JSON_DEPTH}"
                        )
                    }
                }
                b']' | b'}' => depth = depth.saturating_sub(1),
                _ => {}
            }
        }
    }
    Ok(())
}
/// Whether the database can store the value.
pub fn is_storable(value: &JsonValue) -> bool {
    let mut todo = vec![(value, 1)];
    while let Some((value, depth)) = todo.pop() {
        let mut add = |inner| todo.push((inner, depth + 1));
        match value {
            JsonValue::Array(_) | JsonValue::Object(_) if depth > MAX_STORED_DEPTH => return false,
            JsonValue::Array(values) => values.iter().for_each(&mut add),
            JsonValue::Object(values) => values.values().for_each(&mut add),
            _ => {}
        }
    }
    true
}

/// Parses a validated token stream in one pass, keeping all work on heap stacks.
pub fn parse_json_value(text: &str) -> Result<JsonValue> {
    validate_json_depth(text.as_bytes())?;
    let raw: Box<serde_json::value::RawValue> = serde_json::from_str(text)?;
    let text = raw.get();
    let bytes = text.as_bytes();
    enum Frame {
        Array(Vec<JsonValue>),
        Object(BTreeMap<String, JsonValue>, Option<String>),
    }
    fn emit(v: JsonValue, stack: &mut [Frame], root: &mut Option<JsonValue>) {
        match stack.last_mut() {
            Some(Frame::Array(vs)) => vs.push(v),
            Some(Frame::Object(vs, key)) => {
                vs.insert(key.take().expect("validated object key"), v);
            }
            None => *root = Some(v),
        }
    }
    let mut stack = Vec::new();
    let mut root = None;
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b' ' | b'\n' | b'\r' | b'\t' | b',' | b':' => {
                i += 1;
            }
            b'[' => {
                stack.push(Frame::Array(vec![]));
                i += 1;
            }
            b'{' => {
                stack.push(Frame::Object(BTreeMap::new(), None));
                i += 1;
            }
            b']' | b'}' => {
                let frame = stack.pop().expect("validated container");
                let v = match frame {
                    Frame::Array(v) => JsonValue::Array(v),
                    Frame::Object(v, _) => JsonValue::Object(v),
                };
                emit(v, &mut stack, &mut root);
                i += 1;
            }
            b'"' => {
                let start = i;
                i += 1;
                while bytes[i] != b'"' {
                    if bytes[i] == b'\\' {
                        i += 1
                    }
                    i += 1;
                }
                i += 1;
                let s: String = serde_json::from_str(&text[start..i])?;
                if let Some(Frame::Object(_, key @ None)) = stack.last_mut() {
                    *key = Some(s)
                } else {
                    emit(JsonValue::String(s), &mut stack, &mut root)
                }
            }
            b't' => {
                emit(JsonValue::Bool(true), &mut stack, &mut root);
                i += 4
            }
            b'f' => {
                emit(JsonValue::Bool(false), &mut stack, &mut root);
                i += 5
            }
            b'n' => {
                emit(JsonValue::Null, &mut stack, &mut root);
                i += 4
            }
            _ => {
                let start = i;
                while i < bytes.len()
                    && !matches!(bytes[i], b' ' | b'\n' | b'\r' | b'\t' | b',' | b']' | b'}')
                {
                    i += 1;
                }
                emit(
                    JsonValue::Number(serde_json::Number::from_string_unchecked(
                        text[start..i].to_owned(),
                    )),
                    &mut stack,
                    &mut root,
                );
            }
        }
    }
    root.context("JSON-Wert fehlt")
}
pub fn from_json_value<T: DeserializeOwned>(value: &JsonValue) -> Result<T> {
    let text = value.to_json_string()?;
    validate_json_depth(text.as_bytes())?;
    Ok(serde_json::from_str(&text)?)
}
pub fn to_json_value<T: Serialize + ?Sized>(value: &T) -> Result<JsonValue> {
    parse_json_value(&serde_json::to_string(value)?)
}

/// Conversion consumes standard JSON iteratively, including every nested child.
impl From<serde_json::Value> for JsonValue {
    fn from(value: serde_json::Value) -> Self {
        enum Task {
            Value(serde_json::Value),
            Array(usize),
            Object(Vec<String>),
        }
        let mut todo = vec![Task::Value(value)];
        let mut values = Vec::new();
        while let Some(task) = todo.pop() {
            match task {
                Task::Value(v) => match v {
                    serde_json::Value::Null => values.push(Self::Null),
                    serde_json::Value::Bool(v) => values.push(Self::Bool(v)),
                    serde_json::Value::Number(v) => values.push(Self::Number(v)),
                    serde_json::Value::String(v) => values.push(Self::String(v)),
                    serde_json::Value::Array(v) => {
                        todo.push(Task::Array(v.len()));
                        todo.extend(v.into_iter().rev().map(Task::Value));
                    }
                    serde_json::Value::Object(v) => {
                        let (keys, children): (Vec<_>, Vec<_>) = v.into_iter().unzip();
                        todo.push(Task::Object(keys));
                        todo.extend(children.into_iter().rev().map(Task::Value));
                    }
                },
                Task::Array(n) => {
                    let children = values.split_off(values.len() - n);
                    values.push(Self::Array(children));
                }
                Task::Object(keys) => {
                    let children = values.split_off(values.len() - keys.len());
                    values.push(Self::Object(keys.into_iter().zip(children).collect()));
                }
            }
        }
        values.pop().expect("one JSON root")
    }
}
macro_rules! number_from{($($t:ty),*)=>{$(impl From<$t> for JsonValue{fn from(v:$t)->Self{Self::Number(v.into())}})*};}
number_from!(i8, i16, i32, i64, u8, u16, u32, u64, usize, isize);
impl From<bool> for JsonValue {
    fn from(v: bool) -> Self {
        Self::Bool(v)
    }
}
impl From<String> for JsonValue {
    fn from(v: String) -> Self {
        Self::String(v)
    }
}
impl From<&str> for JsonValue {
    fn from(v: &str) -> Self {
        Self::String(v.into())
    }
}
impl PartialEq<str> for JsonValue {
    fn eq(&self, v: &str) -> bool {
        self.as_str() == Some(v)
    }
}
impl PartialEq<&str> for JsonValue {
    fn eq(&self, v: &&str) -> bool {
        self == *v
    }
}
impl PartialEq<String> for JsonValue {
    fn eq(&self, v: &String) -> bool {
        self == v.as_str()
    }
}
impl PartialEq<serde_json::Value> for JsonValue {
    fn eq(&self, other: &serde_json::Value) -> bool {
        let mut pending = vec![(self, other)];
        while let Some((a, b)) = pending.pop() {
            match (a, b) {
                (Self::Null, serde_json::Value::Null) => {}
                (Self::Bool(a), serde_json::Value::Bool(b)) if a == b => {}
                (Self::Number(a), serde_json::Value::Number(b)) if a == b => {}
                (Self::String(a), serde_json::Value::String(b)) if a == b => {}
                (Self::Array(a), serde_json::Value::Array(b)) if a.len() == b.len() => {
                    pending.extend(a.iter().zip(b))
                }
                (Self::Object(a), serde_json::Value::Object(b)) if a.len() == b.len() => {
                    for (key, av) in a {
                        let Some(bv) = b.get(key) else { return false };
                        pending.push((av, bv));
                    }
                }
                _ => return false,
            }
        }
        true
    }
}

pub trait JsonIndex {
    fn get<'a>(&self, value: &'a JsonValue) -> Option<&'a JsonValue>;
    fn insert<'a>(&self, value: &'a mut JsonValue) -> &'a mut JsonValue;
}
impl JsonIndex for str {
    fn get<'a>(&self, v: &'a JsonValue) -> Option<&'a JsonValue> {
        v.as_object()?.get(self)
    }
    fn insert<'a>(&self, v: &'a mut JsonValue) -> &'a mut JsonValue {
        if v.is_null() {
            *v = JsonValue::Object(BTreeMap::new())
        }
        v.as_object_mut()
            .expect("JSON object index")
            .entry(self.into())
            .or_default()
    }
}
impl JsonIndex for String {
    fn get<'a>(&self, v: &'a JsonValue) -> Option<&'a JsonValue> {
        JsonIndex::get(self.as_str(), v)
    }
    fn insert<'a>(&self, v: &'a mut JsonValue) -> &'a mut JsonValue {
        JsonIndex::insert(self.as_str(), v)
    }
}
impl JsonIndex for usize {
    fn get<'a>(&self, v: &'a JsonValue) -> Option<&'a JsonValue> {
        v.as_array()?.get(*self)
    }
    fn insert<'a>(&self, v: &'a mut JsonValue) -> &'a mut JsonValue {
        &mut v.as_array_mut().expect("JSON array index")[*self]
    }
}
impl<I: JsonIndex + ?Sized> JsonIndex for &I {
    fn get<'a>(&self, v: &'a JsonValue) -> Option<&'a JsonValue> {
        (**self).get(v)
    }
    fn insert<'a>(&self, v: &'a mut JsonValue) -> &'a mut JsonValue {
        (**self).insert(v)
    }
}
impl<I: JsonIndex> Index<I> for JsonValue {
    type Output = JsonValue;
    fn index(&self, i: I) -> &Self {
        static NULL: JsonValue = JsonValue::Null;
        i.get(self).unwrap_or(&NULL)
    }
}
impl<I: JsonIndex> IndexMut<I> for JsonValue {
    fn index_mut(&mut self, i: I) -> &mut Self {
        i.insert(self)
    }
}

// JSON literal grammar adapted from serde_json 1.0.154 (serde-rs/json contributors),
// licensed under MIT OR Apache-2.0, included in the dependency license notices.
/// Construct owned JSON without routing interpolated values through a recursive tree.
#[macro_export]
macro_rules! json_value {($($json:tt)+)=>{$crate::owned_json_internal!($($json)+)};}
#[macro_export]
#[doc(hidden)]
macro_rules! owned_json_internal {

    (@array [$($elems:expr,)*]) => {
        ::std::vec![$($elems,)*]
    };

    (@array [$($elems:expr),*]) => {
        ::std::vec![$($elems),*]
    };

    (@array [$($elems:expr,)*] null $($rest:tt)*) => {
        $crate::owned_json_internal!(@array [$($elems,)* $crate::owned_json_internal!(null)] $($rest)*)
    };

    (@array [$($elems:expr,)*] true $($rest:tt)*) => {
        $crate::owned_json_internal!(@array [$($elems,)* $crate::owned_json_internal!(true)] $($rest)*)
    };

    (@array [$($elems:expr,)*] false $($rest:tt)*) => {
        $crate::owned_json_internal!(@array [$($elems,)* $crate::owned_json_internal!(false)] $($rest)*)
    };

    (@array [$($elems:expr,)*] [$($array:tt)*] $($rest:tt)*) => {
        $crate::owned_json_internal!(@array [$($elems,)* $crate::owned_json_internal!([$($array)*])] $($rest)*)
    };

    (@array [$($elems:expr,)*] {$($map:tt)*} $($rest:tt)*) => {
        $crate::owned_json_internal!(@array [$($elems,)* $crate::owned_json_internal!({$($map)*})] $($rest)*)
    };

    (@array [$($elems:expr,)*] $next:expr, $($rest:tt)*) => {
        $crate::owned_json_internal!(@array [$($elems,)* $crate::owned_json_internal!($next),] $($rest)*)
    };

    (@array [$($elems:expr,)*] $last:expr) => {
        $crate::owned_json_internal!(@array [$($elems,)* $crate::owned_json_internal!($last)])
    };

    (@array [$($elems:expr),*] , $($rest:tt)*) => {
        $crate::owned_json_internal!(@array [$($elems,)*] $($rest)*)
    };

    (@array [$($elems:expr),*] $unexpected:tt $($rest:tt)*) => {
        $crate::owned_json_unexpected!($unexpected)
    };


    (@object $object:ident () () ()) => {};

    (@object $object:ident [$($key:tt)+] ($value:expr) , $($rest:tt)*) => {
        let _ = $object.insert(($($key)+).into(), $value);
        $crate::owned_json_internal!(@object $object () ($($rest)*) ($($rest)*));
    };

    (@object $object:ident [$($key:tt)+] ($value:expr) $unexpected:tt $($rest:tt)*) => {
        $crate::owned_json_unexpected!($unexpected);
    };

    (@object $object:ident [$($key:tt)+] ($value:expr)) => {
        let _ = $object.insert(($($key)+).into(), $value);
    };

    (@object $object:ident ($($key:tt)+) (: null $($rest:tt)*) $copy:tt) => {
        $crate::owned_json_internal!(@object $object [$($key)+] ($crate::owned_json_internal!(null)) $($rest)*);
    };

    (@object $object:ident ($($key:tt)+) (: true $($rest:tt)*) $copy:tt) => {
        $crate::owned_json_internal!(@object $object [$($key)+] ($crate::owned_json_internal!(true)) $($rest)*);
    };

    (@object $object:ident ($($key:tt)+) (: false $($rest:tt)*) $copy:tt) => {
        $crate::owned_json_internal!(@object $object [$($key)+] ($crate::owned_json_internal!(false)) $($rest)*);
    };

    (@object $object:ident ($($key:tt)+) (: [$($array:tt)*] $($rest:tt)*) $copy:tt) => {
        $crate::owned_json_internal!(@object $object [$($key)+] ($crate::owned_json_internal!([$($array)*])) $($rest)*);
    };

    (@object $object:ident ($($key:tt)+) (: {$($map:tt)*} $($rest:tt)*) $copy:tt) => {
        $crate::owned_json_internal!(@object $object [$($key)+] ($crate::owned_json_internal!({$($map)*})) $($rest)*);
    };

    (@object $object:ident ($($key:tt)+) (: $value:expr , $($rest:tt)*) $copy:tt) => {
        $crate::owned_json_internal!(@object $object [$($key)+] ($crate::owned_json_internal!($value)) , $($rest)*);
    };

    (@object $object:ident ($($key:tt)+) (: $value:expr) $copy:tt) => {
        $crate::owned_json_internal!(@object $object [$($key)+] ($crate::owned_json_internal!($value)));
    };

    (@object $object:ident ($($key:tt)+) (:) $copy:tt) => {
        $crate::owned_json_internal!();
    };

    (@object $object:ident ($($key:tt)+) () $copy:tt) => {
        $crate::owned_json_internal!();
    };

    (@object $object:ident () (: $($rest:tt)*) ($colon:tt $($copy:tt)*)) => {
        $crate::owned_json_unexpected!($colon);
    };

    (@object $object:ident ($($key:tt)*) (, $($rest:tt)*) ($comma:tt $($copy:tt)*)) => {
        $crate::owned_json_unexpected!($comma);
    };

    (@object $object:ident () (($key:expr) : $($rest:tt)*) $copy:tt) => {
        $crate::owned_json_internal!(@object $object ($key) (: $($rest)*) (: $($rest)*));
    };

    (@object $object:ident ($($key:tt)*) (: $($unexpected:tt)+) $copy:tt) => {
        $crate::owned_json_expect_expr_comma!($($unexpected)+);
    };

    (@object $object:ident ($($key:tt)*) ($tt:tt $($rest:tt)*) $copy:tt) => {
        $crate::owned_json_internal!(@object $object ($($key)* $tt) ($($rest)*) ($($rest)*));
    };


    (null) => {
        $crate::domain::JsonValue::Null
    };

    (true) => {
        $crate::domain::JsonValue::Bool(true)
    };

    (false) => {
        $crate::domain::JsonValue::Bool(false)
    };

    ([]) => {
        $crate::domain::JsonValue::Array(::std::vec![])
    };

    ([ $($tt:tt)+ ]) => {
        $crate::domain::JsonValue::Array($crate::owned_json_internal!(@array [] $($tt)+))
    };

    ({}) => {
        $crate::domain::JsonValue::Object(::std::collections::BTreeMap::new())
    };

    ({ $($tt:tt)+ }) => {
        $crate::domain::JsonValue::Object({
            let mut object = ::std::collections::BTreeMap::new();
            $crate::owned_json_internal!(@object object () ($($tt)+) ($($tt)+));
            object
        })
    };

    ($other:expr) => {
        $crate::domain::to_json_value(&$other).unwrap()
    };
}

#[macro_export]
#[doc(hidden)]
macro_rules! owned_json_vec {
    ($($content:tt)*) => {
        vec![$($content)*]
    };
}

#[macro_export]
#[doc(hidden)]
macro_rules! owned_json_unexpected {
    () => {};
}

#[macro_export]
#[doc(hidden)]
macro_rules! owned_json_expect_expr_comma {
    ($e:expr , $($tt:tt)*) => {};
}

#[cfg(test)]
mod tests {
    use super::*;
    fn nested(depth: usize, object: bool, leaf: &str) -> String {
        if object {
            format!("{}{leaf}{}", "{\"x\":".repeat(depth), "}".repeat(depth))
        } else {
            format!("{}{leaf}{}", "[".repeat(depth), "]".repeat(depth))
        }
    }
    #[test]
    fn iterative_json_child() {
        if std::env::var_os("MITTAGSBAND_JSON_DEPTH_CHILD").is_none() {
            return;
        }
        std::thread::Builder::new()
            .stack_size(2 << 20)
            .spawn(|| {
                for object in [false, true] {
                    let raw = nested(MAX_JSON_DEPTH, object, "5e0");
                    let value = parse_json_value(&raw).unwrap();
                    let cloned = value.clone();
                    assert_eq!(value, cloned);
                    assert_eq!(serde_json::to_string(&value).unwrap(), raw);
                    assert_eq!(format!("{value:?}"), raw);
                    let different =
                        parse_json_value(&nested(MAX_JSON_DEPTH, object, "5e+0")).unwrap();
                    assert_ne!(value, different);
                    drop(cloned);
                    drop(different);
                    drop(value);
                }
                let mut standard = serde_json::Value::Null;
                for _ in 0..MAX_JSON_DEPTH {
                    standard = serde_json::Value::Array(vec![standard]);
                }
                let own = JsonValue::from(standard);
                let mut standard = serde_json::Value::Null;
                for _ in 0..MAX_JSON_DEPTH {
                    standard = serde_json::Value::Array(vec![standard]);
                }
                assert!(own == standard);
                assert_eq!(own, JsonValue::from(standard));
                for object in [false, true] {
                    assert!(parse_json_value(&nested(MAX_JSON_DEPTH + 1, object, "0")).is_err());
                }
            })
            .unwrap()
            .join()
            .unwrap();
    }
    #[test]
    fn ten_thousand_levels_do_not_overflow_a_two_mib_stack() {
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "domain::json::tests::iterative_json_child",
                "--nocapture",
            ])
            .env("MITTAGSBAND_JSON_DEPTH_CHILD", "1")
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "stdout: {}\nstderr: {}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }
    #[test]
    fn literals_and_mutation_preserve_exact_values() {
        let deep = parse_json_value(&nested(500, true, "5e0")).unwrap();
        let mut value = crate::json_value!({"nested":deep,"array":[null,true,2,"text"]});
        assert_eq!(value["nested"], deep);
        value["array"][0usize] = JsonValue::from("changed");
        assert_eq!(value["array"][0usize], "changed");
        assert_eq!(value["array"][2usize].as_i64(), Some(2));
        assert!(value["absent"].is_null());
        value["created"]["child"] = JsonValue::Bool(false);
        assert_eq!(value["created"]["child"].as_bool(), Some(false));
    }
    #[test]
    fn shallow_parser_matches_standard_json_semantics() {
        for raw in [
            "null",
            "true",
            "false",
            "0",
            "-17",
            "9007199254740993",
            r#""quote: \" slash: \\ tab: \t line: \n umlaut: ä \u00e4""#,
            r#"{"\u006bey":"\ud83d\ude00","escaped\"key":"a/b","empty":[]}"#,
            r#"[[],{},null,true,false,0,-1,[[{"b":2,"a":1}]] ]"#,
            r#"{"z":0,"a":{"last":false,"first":true},"duplicate":1,"duplicate":2}"#,
            r#"{"duplicate":{"discarded":[1]},"duplicate":{"kept":null}}"#,
        ] {
            let reference: serde_json::Value = serde_json::from_str(raw).unwrap();
            let own = parse_json_value(raw).unwrap();
            let encoded = serde_json::to_string(&own).unwrap();
            let actual: serde_json::Value = serde_json::from_str(&encoded).unwrap();
            assert_eq!(actual, reference, "{raw}");
            assert_eq!(own, JsonValue::from(reference));
            assert_eq!(own, own.clone());
        }
        for raw in [
            "",
            " ",
            "[1,]",
            "{\"a\":1,}",
            "[true false]",
            "null true",
            "{bad}",
            "\"unterminated",
            "[NaN]",
            "1e",
            "01",
            "true trailing",
        ] {
            assert!(parse_json_value(raw).is_err(), "{raw}");
        }
    }
    #[test]
    fn canonical_order_escapes_duplicates_and_invalid_numbers() {
        let value =
            parse_json_value(r#"{"z":"a\\\"b","b":2,"b":3,"a":[-0,5E+00,1e-1000000]}"#).unwrap();
        assert_eq!(
            value.to_string(),
            r#"{"a":[-0,5E+00,1e-1000000],"b":3,"z":"a\\\"b"}"#
        );
        let invalid =
            JsonValue::Number(serde_json::Number::from_string_unchecked("invalid".into()));
        assert!(serde_json::to_string(&invalid).is_err());
        for raw in ["[", "{", "{\"a\":}", "00", "{} {}"] {
            assert!(parse_json_value(raw).is_err());
        }
    }
}
