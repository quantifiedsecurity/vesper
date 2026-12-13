// Synthetic metadata exercises object identity and binding. The separate
// kernel replay test builds and audits actual Lean artifacts.
pub fn audit_for(module: &str, olean: &[u8]) -> String {
    let digest = |bytes: &[u8]| blake3::hash(bytes).to_hex().to_string();
    serde_json::json!({
        "schema_version": 1, "status": "audited", "accepted": true,
        "kernel_replayed": true, "cache_eligible": false, "module": module,
        "lean_version": "test fixture", "lean_binary_blake3": digest(b"fixture binary"),
        "auditor_blake3": digest(b"fixture auditor"),
        "artifact_inventory_blake3": digest(olean), "checked_constants": 3,
        "allowed_axioms": [], "forbidden_axioms": [],
        "theorems": [{"name": "Codex.Broker.commit_slot", "axioms": [], "type_repr": "True"}],
        "artifact_files": [{"path": format!("{module}.olean"), "bytes": olean.len(), "blake3": digest(olean)}],
        "imports": []
    }).to_string()
}
