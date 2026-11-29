// check-secrets fixture: breaks the rule by naming the key's wrapper type.
pub fn read_key(value: switchloft_sys::secrets::Secret) {
    let _ = value;
}
