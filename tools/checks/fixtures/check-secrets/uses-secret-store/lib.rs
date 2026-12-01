// check-secrets fixture: breaks the rule by naming the store trait.
pub fn keys(store: &dyn switchloft_sys::secrets::SecretStore) {
    let _ = store;
}
