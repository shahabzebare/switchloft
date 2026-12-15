//! Message acks: the delivery ticks (research receiving §4.3, sending §5.11).

use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// How far a message got. WAHA sends it as the integer `ack` (-1 to 4) next
/// to an `ackName`.
///
/// A `null` ack (incoming channel posts, research channels §3.5) is decoded as
/// `Option<Ack>::None`.
///
/// **In a payload, decode it with [`Ack::deserialize_lenient`]:**
/// `#[serde(default, deserialize_with = "Ack::deserialize_lenient")]` on an
/// `Option<Ack>` field. The plain `Deserialize` impl is strict: a code WAHA
/// doesn't define is an error, which fails the whole payload.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Ack {
    /// `-1`, `ERROR`: sending failed.
    Error = -1,
    /// `0`, `PENDING`: not yet on the server.
    Pending = 0,
    /// `1`, `SERVER`: on WhatsApp's server (one grey tick).
    Server = 1,
    /// `2`, `DEVICE`: delivered to the recipient's device (two grey ticks).
    Device = 2,
    /// `3`, `READ`: read, or a status viewed (two blue ticks).
    Read = 3,
    /// `4`, `PLAYED`: a voice note or video played.
    Played = 4,
}

impl Ack {
    /// The integer WAHA sends.
    pub const fn code(self) -> i8 {
        self as i8
    }

    /// The ack for a WAHA integer, or `None` for a code WAHA doesn't define.
    pub const fn from_code(code: i64) -> Option<Self> {
        match code {
            -1 => Some(Ack::Error),
            0 => Some(Ack::Pending),
            1 => Some(Ack::Server),
            2 => Some(Ack::Device),
            3 => Some(Ack::Read),
            4 => Some(Ack::Played),
            _ => None,
        }
    }

    /// Decodes an optional ack leniently: `null`, a missing field, a code
    /// WAHA doesn't define or a non-integer all give `None`, so a newer WAHA
    /// never fails the payload. This is the decoder for every `Option<Ack>`
    /// payload field:
    ///
    /// ```
    /// # use waha_types::Ack;
    /// #[derive(serde::Deserialize)]
    /// struct AckBody {
    ///     #[serde(default, deserialize_with = "Ack::deserialize_lenient")]
    ///     ack: Option<Ack>,
    /// }
    /// let body: AckBody = serde_json::from_str(r#"{"ack": 9}"#)?;
    /// assert_eq!(body.ack, None);
    /// # Ok::<(), serde_json::Error>(())
    /// ```
    ///
    /// # Errors
    ///
    /// Only when the input isn't valid JSON.
    pub fn deserialize_lenient<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Option<Ack>, D::Error> {
        let value = serde_json::Value::deserialize(deserializer)?;
        Ok(value.as_i64().and_then(Ack::from_code))
    }

    /// Combines the stored ack with a newly received one.
    ///
    /// Acks never move backwards, and `Error` replaces only `Pending` (spec
    /// R7). Acks rank `Pending < Error < Server < Device < Read < Played`, and
    /// the higher one wins, so a late `Pending` never hides a failure and a
    /// late `Error` never hides a delivery. The result doesn't depend on the
    /// order acks arrive in.
    #[must_use]
    pub fn merge(self, new: Ack) -> Ack {
        if new.rank() > self.rank() { new } else { self }
    }

    /// The merge order: `Error` sits just above `Pending`.
    const fn rank(self) -> u8 {
        match self {
            Ack::Pending => 0,
            Ack::Error => 1,
            Ack::Server => 2,
            Ack::Device => 3,
            Ack::Read => 4,
            Ack::Played => 5,
        }
    }
}

impl Serialize for Ack {
    /// The integer WAHA sends.
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_i8(self.code())
    }
}

impl<'de> Deserialize<'de> for Ack {
    /// Strict: an integer WAHA doesn't define is an error. Payload fields
    /// use [`Ack::deserialize_lenient`] instead.
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let code = i64::deserialize(deserializer)?;
        Ack::from_code(code).ok_or_else(|| serde::de::Error::custom("unknown ack code"))
    }
}

crate::wire_leaf!(Ack);

#[cfg(test)]
mod tests {
    use super::*;
    use Ack::{Device, Error, Pending, Played, Read, Server};
    use proptest::prelude::*;

    const ALL: [Ack; 6] = [Error, Pending, Server, Device, Read, Played];

    #[test]
    fn ack_codes_match_waha() {
        let codes = [
            (Error, -1),
            (Pending, 0),
            (Server, 1),
            (Device, 2),
            (Read, 3),
            (Played, 4),
        ];
        for (ack, code) in codes {
            assert_eq!(ack.code(), code, "{ack:?}");
            assert_eq!(Ack::from_code(i64::from(code)), Some(ack), "{code}");
        }
        for unknown in [-2, 5, 100, i64::MIN, i64::MAX] {
            assert_eq!(Ack::from_code(unknown), None, "{unknown}");
        }
    }

    #[test]
    fn null_ack_decodes_to_none() {
        #[derive(Deserialize)]
        struct Body {
            #[serde(default)]
            ack: Option<Ack>,
        }
        assert_eq!(
            serde_json::from_str::<Body>(r#"{"ack":null}"#)
                .ok()
                .map(|b| b.ack),
            Some(None)
        );
        assert_eq!(
            serde_json::from_str::<Body>("{}").ok().map(|b| b.ack),
            Some(None)
        );
        for ack in ALL {
            let json = format!(r#"{{"ack":{}}}"#, ack.code());
            assert_eq!(
                serde_json::from_str::<Body>(&json).ok().map(|b| b.ack),
                Some(Some(ack))
            );
            assert_eq!(
                serde_json::to_string(&ack).ok(),
                Some(ack.code().to_string())
            );
        }
        assert!(
            serde_json::from_str::<Ack>("5").is_err(),
            "Ack itself is strict"
        );
        assert!(serde_json::from_str::<Ack>(r#""READ""#).is_err());
    }

    /// AC3: `EXPECTED[old][new]` for every pair, in the order of `ALL`.
    #[test]
    fn ack_merge_covers_all_36_pairs() {
        #[rustfmt::skip]
        const EXPECTED: [[Ack; 6]; 6] = [
            // old \ new:  Error,  Pending, Server, Device, Read,   Played
            /* Error   */ [Error,  Error,   Server, Device, Read,   Played],
            /* Pending */ [Error,  Pending, Server, Device, Read,   Played],
            /* Server  */ [Server, Server,  Server, Device, Read,   Played],
            /* Device  */ [Device, Device,  Device, Device, Read,   Played],
            /* Read    */ [Read,   Read,    Read,   Read,   Read,   Played],
            /* Played  */ [Played, Played,  Played, Played, Played, Played],
        ];
        let mut checked = 0;
        for (row, old) in ALL.into_iter().enumerate() {
            for (column, new) in ALL.into_iter().enumerate() {
                assert_eq!(
                    old.merge(new),
                    EXPECTED[row][column],
                    "{old:?}.merge({new:?})"
                );
                checked += 1;
            }
        }
        assert_eq!(checked, 36);
    }

    #[test]
    fn error_replaces_only_pending() {
        for old in ALL {
            let merged = old.merge(Error);
            if old == Pending || old == Error {
                assert_eq!(merged, Error, "{old:?}");
            } else {
                assert_eq!(merged, old, "{old:?}");
            }
        }
    }

    fn arb_ack() -> impl Strategy<Value = Ack> {
        proptest::sample::select(ALL.to_vec())
    }

    proptest! {
        #[test]
        fn ack_never_moves_backwards(old in arb_ack(), new in arb_ack()) {
            let merged = old.merge(new);
            prop_assert!(merged == old || merged == new);
            // Once past Pending, the stored ack never goes back to Pending or Error,
            // and a delivered ack never drops to a lower code.
            if old != Pending && old != Error {
                prop_assert!(merged.code() >= old.code(), "{old:?} + {new:?} = {merged:?}");
            }
            if old == Pending {
                prop_assert_eq!(merged, new);
            }
            prop_assert_eq!(merged.merge(old), merged);
            prop_assert_eq!(merged.merge(new), merged);
        }

        #[test]
        fn prop_ack_merge_is_order_independent(
            acks in proptest::collection::vec(arb_ack(), 1..12)
                .prop_flat_map(|acks| (Just(acks.clone()), Just(acks).prop_shuffle()))
        ) {
            let (in_order, shuffled) = acks;
            let fold = |acks: &[Ack]| acks.iter().fold(Pending, |stored, &new| stored.merge(new));
            prop_assert_eq!(fold(&in_order), fold(&shuffled));
        }

        #[test]
        fn prop_ack_merge_is_commutative_and_associative(
            a in arb_ack(), b in arb_ack(), c in arb_ack()
        ) {
            prop_assert_eq!(a.merge(b), b.merge(a));
            prop_assert_eq!(a.merge(b).merge(c), a.merge(b.merge(c)));
            prop_assert_eq!(a.merge(a), a);
        }
    }
}
