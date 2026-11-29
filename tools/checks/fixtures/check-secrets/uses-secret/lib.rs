// check-secrets fixture: breaks the rule by naming the Secret type.
pub fn read_key(value: switchloft_sys::secrets::Secret) {
    let _ = value;
}
