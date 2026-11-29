// check-secrets fixture: breaks the rule by reading a key's value.
// (It does not name the type, so only the `expose(` pattern catches it.)
pub fn leak(key: &impl KeyLike) -> String {
    key.expose().to_owned()
}

pub trait KeyLike {
    fn expose(&self) -> &str;
}
