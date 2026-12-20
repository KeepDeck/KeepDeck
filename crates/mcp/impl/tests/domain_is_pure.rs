use std::path::Path;

#[test]
fn the_registry_has_no_transport_or_host_dependencies() {
    let domain = keepdeck_purity::read(
        Path::new(env!("CARGO_MANIFEST_DIR")),
        &["keepdeck_fsm", "serde"],
    );
    assert!(domain.dependencies.contains("rmcp"));
    assert!(!domain.files.is_empty());
    assert!(domain.breaches.is_empty(), "{}", domain.breaches.join("\n"));
}
