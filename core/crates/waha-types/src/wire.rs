//! Which JSON fields the models have, so that the contract test (spec M1-07)
//! can compare them with WAHA's OpenAPI document. Nothing else needs this.
//!
//! [`WireType`] gives a type's [`Shape`]. Models implement it with
//! [`wire_model!`](crate::wire_model), which lists a struct's fields and
//! can't go stale unnoticed:
//!
//! - a field that isn't listed doesn't compile (the error is "pattern requires
//!   `..`");
//! - whether a field is optional, and what is inside it, comes from its type;
//! - for a response, [`Model::decoded`] has the names serde really reads, and
//!   the contract test compares the two lists;
//! - for a request, a `waha-api` test compares the list with the bodies that
//!   the endpoint functions send.

use std::collections::BTreeMap;

use serde::de::value::Error;
use serde::de::{DeserializeOwned, Error as _, IgnoredAny, Visitor};
use serde::{Deserializer, forward_to_deserialize_any};
use serde_json::{Map, Number, Value};

/// A type that is, or is part of, a JSON body.
pub trait WireType {
    /// Whether the JSON can lack the value: an `Option`.
    const OPTIONAL: bool = false;

    /// What the value's JSON looks like.
    fn shape() -> Shape;
}

/// What the JSON of a [`WireType`] looks like.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Shape {
    /// Nothing to compare: a string, a number, a bool, an enum, or JSON that
    /// the app keeps untyped or doesn't read.
    Leaf,
    /// An object.
    Object(Model),
    /// An array.
    List(Box<Shape>),
    /// One of several objects, such as a file sent as a link or as its bytes.
    OneOf(Vec<Model>),
}

/// An object's fields.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Model {
    /// The Rust type, for messages.
    pub name: &'static str,
    /// The fields.
    pub fields: Vec<Field>,
    /// The names that the type's derived `Deserialize` reads. `None` for a
    /// request, and for a type whose `Deserialize` doesn't tell them (written
    /// by hand, or with `#[serde(flatten)]`).
    pub decoded: Option<&'static [&'static str]>,
}

/// One field of a [`Model`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Field {
    /// The name in the JSON.
    pub name: String,
    /// In a response, whether the field is anything but an `Option`. In a
    /// request, whether every body has it.
    pub required: bool,
    /// What is in it.
    pub shape: Shape,
}

impl Field {
    /// A field that holds a `T`.
    pub fn new<T: WireType>(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            required: !T::OPTIONAL,
            shape: T::shape(),
        }
    }

    /// [`Self::new`] with the type of what `_get` returns.
    #[doc(hidden)]
    pub fn typed<M, T: WireType>(name: impl Into<String>, _get: fn(&M) -> &T) -> Self {
        Self::new::<T>(name)
    }

    /// The field, when some bodies leave it out although its type isn't an
    /// `Option`.
    #[doc(hidden)]
    #[must_use]
    pub fn sometimes(self) -> Self {
        Self {
            required: false,
            ..self
        }
    }
}

impl Shape {
    /// The object with one more field, as `#[serde(flatten)]` merges two.
    /// Anything but an object stays as it is.
    #[must_use]
    pub fn with(self, field: Field) -> Self {
        match self {
            Shape::Object(mut model) => {
                model.fields.push(field);
                model.decoded = None;
                Shape::Object(model)
            }
            other => other,
        }
    }
}

/// The names that `T`'s derived `Deserialize` asks for. `None` when it doesn't
/// decode as a plain struct.
#[doc(hidden)]
pub fn decoded_fields<T: DeserializeOwned>() -> Option<&'static [&'static str]> {
    let mut fields = None;
    // Always an error: there is nothing to decode, only names to note.
    let _ = T::deserialize(NameProbe(&mut fields));
    fields
}

/// A deserializer without data. A derived `Deserialize` passes its field
/// names to `deserialize_struct`, and this one keeps them.
struct NameProbe<'a>(&'a mut Option<&'static [&'static str]>);

impl NameProbe<'_> {
    fn no_data<T>() -> Result<T, Error> {
        Err(Error::custom("the probe has no data"))
    }
}

impl<'de> Deserializer<'de> for NameProbe<'_> {
    type Error = Error;

    fn deserialize_struct<V: Visitor<'de>>(
        self,
        _name: &'static str,
        fields: &'static [&'static str],
        _visitor: V,
    ) -> Result<V::Value, Error> {
        *self.0 = Some(fields);
        Self::no_data()
    }

    fn deserialize_any<V: Visitor<'de>>(self, _visitor: V) -> Result<V::Value, Error> {
        Self::no_data()
    }

    forward_to_deserialize_any! {
        bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string
        bytes byte_buf option unit unit_struct newtype_struct seq tuple
        tuple_struct map enum identifier ignored_any
    }
}

/// The field's name as `#[serde(rename_all = "camelCase")]` writes it.
#[doc(hidden)]
pub fn camel_case(field: &str) -> String {
    let mut words = field.split('_');
    let mut name = words.next().unwrap_or_default().to_owned();
    for word in words {
        let mut letters = word.chars();
        name.extend(letters.next().map(|first| first.to_ascii_uppercase()));
        name.push_str(letters.as_str());
    }
    name
}

/// Implements [`WireType`] for a model by listing its fields.
///
/// Write a field's JSON name only when it isn't the Rust name in camelCase.
///
/// ```
/// # use serde::{Deserialize, Serialize};
/// #[derive(Deserialize)]
/// #[serde(rename_all = "camelCase")]
/// struct Answer {
///     chat_id: Option<String>,
///     #[serde(rename = "_data")]
///     data: serde_json::Value,
/// }
/// waha_types::wire_model!(response Answer { chat_id, data = "_data" });
///
/// /// `mentions` is left out when it is empty. (`response Type as Other`
/// /// takes serde's names from `Other`, the type that is really decoded.)
/// #[derive(Serialize)]
/// struct Question {
///     text: String,
///     #[serde(skip_serializing_if = "Vec::is_empty")]
///     mentions: Vec<String>,
/// }
/// waha_types::wire_model!(request Question { text } sometimes { mentions });
/// ```
///
/// `open { extra }` after a request's fields names a flattened map of the
/// keys that the model doesn't know.
#[macro_export]
macro_rules! wire_model {
    (response $model:ident { $($field:ident $(= $name:literal)?),* $(,)? }) => {
        $crate::wire_model!(response $model as $model { $($field $(= $name)?),* });
    };
    (response $model:ident as $decoded:ident { $($field:ident $(= $name:literal)?),* $(,)? }) => {
        impl $crate::WireType for $model {
            fn shape() -> $crate::Shape {
                // Doesn't compile when a field isn't listed.
                let _ = |$model { $($field: _),* }: Self| ();
                $crate::Shape::Object($crate::Model {
                    name: stringify!($model),
                    fields: vec![$($crate::Field::typed(
                        $crate::wire_model!(@name $field $(= $name)?),
                        |model: &Self| &model.$field,
                    )),*],
                    decoded: $crate::decoded_fields::<$decoded>(),
                })
            }
        }
    };
    (
        request $model:ident $(<$life:lifetime>)? { $($field:ident $(= $name:literal)?),* $(,)? }
        $(sometimes { $($maybe:ident $(= $maybe_name:literal)?),* $(,)? })?
        $(open { $extra:ident })?
    ) => {
        impl $crate::WireType for $model $(<$life>)? {
            fn shape() -> $crate::Shape {
                // Doesn't compile when a field isn't listed.
                let _ = |$model { $($field: _,)* $($($maybe: _,)*)? $($extra: _)? }: Self| ();
                $crate::Shape::Object($crate::Model {
                    name: stringify!($model),
                    fields: vec![
                        $($crate::Field::typed(
                            $crate::wire_model!(@name $field $(= $name)?),
                            |model: &Self| &model.$field,
                        ),)*
                        $($($crate::Field::typed(
                            $crate::wire_model!(@name $maybe $(= $maybe_name)?),
                            |model: &Self| &model.$maybe,
                        ).sometimes(),)*)?
                    ],
                    decoded: None,
                })
            }
        }
    };
    (@name $field:ident) => { $crate::camel_case(stringify!($field)) };
    (@name $field:ident = $name:literal) => { $name };
}

/// Implements [`WireType`] for types with no fields to compare.
#[macro_export]
macro_rules! wire_leaf {
    ($($leaf:ty),+ $(,)?) => {
        $(impl $crate::WireType for $leaf {
            fn shape() -> $crate::Shape {
                $crate::Shape::Leaf
            }
        })+
    };
}

wire_leaf!(
    bool,
    i64,
    u64,
    str,
    String,
    Number,
    Value,
    Map<String, Value>,
    BTreeMap<String, String>,
    IgnoredAny,
);

impl<T: WireType + ?Sized> WireType for &T {
    const OPTIONAL: bool = T::OPTIONAL;

    fn shape() -> Shape {
        T::shape()
    }
}

impl<T: WireType> WireType for Box<T> {
    const OPTIONAL: bool = T::OPTIONAL;

    fn shape() -> Shape {
        T::shape()
    }
}

impl<T: WireType> WireType for Option<T> {
    const OPTIONAL: bool = true;

    fn shape() -> Shape {
        T::shape()
    }
}

impl<T: WireType> WireType for Vec<T> {
    fn shape() -> Shape {
        Shape::List(Box::new(T::shape()))
    }
}

#[cfg(test)]
mod tests {
    use serde::{Deserialize, Serialize};

    use super::*;

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    #[allow(dead_code, reason = "only its field list is used")]
    struct Inner {
        is_active: bool,
    }

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    #[allow(dead_code, reason = "only its field list is used")]
    struct Outer {
        id: String,
        push_name: Option<String>,
        #[serde(rename = "_data", default)]
        data: Value,
        one: Box<Inner>,
        many: Option<Vec<Inner>>,
    }

    wire_model!(response Inner { is_active });
    wire_model!(response Outer { id, push_name, data = "_data", one, many });

    #[derive(Serialize)]
    struct Body<'a> {
        text: &'a str,
        id: Option<String>,
        mentions: Vec<String>,
        extra: Map<String, Value>,
    }

    wire_model!(request Body<'_> { text, id } sometimes { mentions } open { extra });

    fn model<T: WireType>() -> Model {
        match T::shape() {
            Shape::Object(model) => model,
            other => panic!("expected an object, got {other:?}"),
        }
    }

    /// Name and `required` of each field.
    fn fields(model: &Model) -> Vec<(&str, bool)> {
        let fields = model.fields.iter();
        fields
            .map(|field| (field.name.as_str(), field.required))
            .collect()
    }

    #[test]
    fn a_response_lists_its_json_names_and_which_are_not_an_option() {
        let outer = model::<Outer>();
        assert_eq!(outer.name, "Outer");
        assert_eq!(
            fields(&outer),
            [
                ("id", true),
                ("pushName", false),
                // It has a default, but it isn't an `Option`.
                ("_data", true),
                ("one", true),
                ("many", false),
            ]
        );
    }

    #[test]
    fn what_is_inside_a_field_comes_from_its_type() {
        let outer = model::<Outer>();
        let inner = Shape::Object(model::<Inner>());
        assert_eq!(fields(&model::<Inner>()), [("isActive", true)]);
        assert_eq!(outer.fields[0].shape, Shape::Leaf);
        assert_eq!(outer.fields[3].shape, inner);
        assert_eq!(outer.fields[4].shape, Shape::List(Box::new(inner)));
    }

    #[test]
    fn a_request_field_that_is_sometimes_left_out_is_not_required() {
        assert_eq!(
            fields(&model::<Body<'_>>()),
            [("text", true), ("id", false), ("mentions", false)]
        );
    }

    /// `decoded` is serde's own list, so it follows a changed `rename` that
    /// the model's list misses.
    #[test]
    fn decoded_has_the_names_that_serde_reads() {
        assert_eq!(
            model::<Outer>().decoded,
            Some(&["id", "pushName", "_data", "one", "many"][..])
        );

        #[derive(Deserialize)]
        #[serde(from = "Inner")]
        struct FromInner;
        impl From<Inner> for FromInner {
            fn from(_: Inner) -> Self {
                Self
            }
        }
        assert_eq!(decoded_fields::<FromInner>(), Some(&["isActive"][..]));

        #[derive(Deserialize)]
        struct Flat {
            #[serde(flatten)]
            _inner: Inner,
        }
        assert_eq!(decoded_fields::<Flat>(), None);
        assert_eq!(decoded_fields::<String>(), None);
    }

    #[test]
    fn a_flattened_field_joins_the_object() {
        let shape = Inner::shape().with(Field::new::<Option<String>>("session"));
        let Shape::Object(model) = shape else {
            panic!("expected an object, got {shape:?}");
        };
        assert_eq!(fields(&model), [("isActive", true), ("session", false)]);
        assert_eq!(model.decoded, None, "serde doesn't tell them any more");
        assert_eq!(String::shape().with(Field::new::<String>("x")), Shape::Leaf);
    }
}
