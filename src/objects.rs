//! Read each object in an API answer from a JSON object. Serde can also
//! deserialize a struct from an array, so `"vpn": []` used to read as the
//! empty detail object a false flag serves.
//!
//! The generator types a member with no properties `serde_json::Value`, which takes any JSON
//! at all, so through 5.9.4 a metadata `sample` row of `1`, `"x"`, `[]`, `true`
//! or `null` came back as the answer. `scripts/generate.sh` points every such
//! member of the generated models here; anything else is an answer this client
//! cannot read, the same retried `server_error` as a member of the wrong type.
//! The public type stays `serde_json::Value`, so each row is a `Value::Object`.

use std::cell::Cell;
use std::collections::HashMap;
use std::fmt;
use std::marker::PhantomData;

use serde::Deserialize;
use serde::de::value::MapAccessDeserializer;
use serde::de::{DeserializeOwned, Deserializer, MapAccess, Visitor};
use serde_json::{Map, Value};
use serde_with::{As, DeserializeAs};

// A caller can store the public models in a format that writes a struct as a
// sequence, even one that reports is_human_readable(). Require objects only
// while reading an API response. Parsing is synchronous and never crosses an
// await. Restore the previous setting even on an error or unwind.
thread_local! {
    static READING_ANSWER: Cell<bool> = const { Cell::new(false) };
}

struct Restore(bool);

impl Drop for Restore {
    fn drop(&mut self) {
        READING_ANSWER.set(self.0);
    }
}

/// Read a whole JSON response, including the check for trailing data.
pub(crate) fn answer<T: DeserializeOwned>(body: &str) -> serde_json::Result<T> {
    let _restore = Restore(READING_ANSWER.replace(true));
    let mut reader = serde_json::Deserializer::from_str(body);
    let result = object(&mut reader)?;
    reader.end()?;
    Ok(result)
}

/// Batch entries are decoded separately so one bad row fails only its address.
pub(crate) fn entry<T: DeserializeOwned>(value: Value) -> serde_json::Result<T> {
    let _restore = Restore(READING_ANSWER.replace(true));
    object(value)
}

/// Require a map before passing its entries to the model's own reader.
pub(crate) fn object<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
    deserializer: D,
) -> Result<T, D::Error> {
    if !READING_ANSWER.get() {
        return T::deserialize(deserializer);
    }
    deserializer.deserialize_map(ReadObject(PhantomData))
}

struct ReadObject<T>(PhantomData<T>);

impl<'de, T: Deserialize<'de>> Visitor<'de> for ReadObject<T> {
    type Value = T;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("an object")
    }

    fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<T, A::Error> {
        T::deserialize(MapAccessDeserializer::new(map))
    }
}

/// A lookup may omit a detail. When present it must be an object.
pub(crate) fn optional_object<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
    deserializer: D,
) -> Result<Option<T>, D::Error> {
    object(deserializer).map(Some)
}

/// Apply the same check to each object in a list or a map of lists.
pub(crate) struct Object;

pub(crate) type List = As<Vec<Object>>;
pub(crate) type Columns = As<HashMap<serde_with::Same, Vec<Object>>>;

impl<'de, T: Deserialize<'de>> DeserializeAs<'de, T> for Object {
    fn deserialize_as<D: Deserializer<'de>>(deserializer: D) -> Result<T, D::Error> {
        object(deserializer)
    }
}

/// The web detail is a list that a lookup can omit.
pub(crate) fn optional_list<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
    deserializer: D,
) -> Result<Option<Vec<T>>, D::Error> {
    List::deserialize(deserializer).map(Some)
}

/// An optional map of lists of objects: metadata's `sample`, its rows keyed by
/// format. A missing one is `None`, by the attribute's `default`, and `null` is
/// refused.
pub(crate) fn option_object_lists<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<HashMap<String, Vec<Value>>>, D::Error> {
    let lists = HashMap::<String, Vec<Map<String, Value>>>::deserialize(deserializer)?;
    let objects = lists
        .into_iter()
        .map(|(key, objects)| (key, objects.into_iter().map(Value::Object).collect()));
    Ok(Some(objects.collect()))
}
