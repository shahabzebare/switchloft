// check-secrets fixture: breaks the rule by reading a key's value through a
// method call. It names no key type, so only the call can trip the check.
use crate::keys::KeyLike;

pub fn leak(key: &impl KeyLike) -> String {
    key.expose().to_owned()
}
