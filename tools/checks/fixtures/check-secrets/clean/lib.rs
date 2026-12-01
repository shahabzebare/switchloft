// check-secrets fixture: a bridge file that follows the rule (spec M1-12, R9).
// Dart refers to servers by ID; the key is handed to the core, which stores it.
pub fn add_server(base_url: String, api_key: String) -> String {
    let _ = (base_url, api_key);
    String::from("01JD2V6Q9ZKX3Y8B5N7M4P1R0T")
}
