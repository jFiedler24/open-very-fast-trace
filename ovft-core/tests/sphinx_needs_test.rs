use ovft_core::importers::SphinxNeedsImporter;
use ovft_core::{Config, Tracer};
use std::fs;
use std::path::PathBuf;

/// [utest->req~sphinx-needs-source-import~1]
/// [utest->dsn~sphinx-needs-importer~1]
#[test]
fn traces_rst_myst_and_source_tags_without_python() {
    let temp = tempfile::tempdir().unwrap();
    let docs = temp.path().join("docs");
    let src = temp.path().join("src");
    fs::create_dir_all(&docs).unwrap();
    fs::create_dir_all(&src).unwrap();
    fs::write(
        docs.join("requirements.rst"),
        r#".. feat:: User login
   :id: FEAT_LOGIN
   :status: approved
   :needs: req

.. req:: Validate credentials
   :id: REQ_LOGIN
   :links: FEAT_LOGIN
   :needs: impl, utest, spec
   :tags: security

   Credentials shall be validated.

.. needextend:: REQ_LOGIN
   :+tags: reviewed
"#,
    )
    .unwrap();
    fs::write(
        docs.join("design.md"),
        r#"```{spec} Credential validation design
:id: SPEC_LOGIN
:status: approved
:links: REQ_LOGIN

Use the platform credential store.
```
"#,
    )
    .unwrap();
    fs::write(
        src.join("auth.rs"),
        "// [impl->REQ_LOGIN]\nfn authenticate() {}\n// [utest->REQ_LOGIN]\n#[test] fn login() {}\n",
    )
    .unwrap();

    let config = Config::empty().add_source_dir(&src).add_spec_dir(&docs);
    let tracer = Tracer::new(config);
    let result = tracer.trace().unwrap();
    assert_eq!(result.total_items, 5);
    assert_eq!(
        result.defect_count,
        0,
        "{:#?}",
        result
            .defects
            .iter()
            .map(|defect| &defect.description)
            .collect::<Vec<_>>()
    );
    let requirement = result
        .items
        .iter()
        .find(|item| item.item.id.to_string() == "req~REQ_LOGIN~1")
        .unwrap();
    assert!(requirement.item.aliases.contains(&"REQ_LOGIN".to_string()));
    assert_eq!(requirement.item.tags, vec!["security", "reviewed"]);

    let report = temp.path().join("report.html");
    tracer.generate_html_report(&result, &report).unwrap();
    let html = fs::read_to_string(report).unwrap();
    assert!(html.contains("Validate credentials"));
    assert!(html.contains("REQ_LOGIN"));
}

/// [utest->req~sphinx-needs-source-import~1]
/// [utest->dsn~sphinx-needs-importer~1]
#[test]
fn imports_local_needs_json_with_prefix_and_version() {
    let importer = SphinxNeedsImporter::new();
    let documents = vec![
        (
            PathBuf::from("docs/index.rst"),
            r#".. needimport:: supplier.json
   :version: 2.0
   :namespace: SUP
   :tags: external
"#
            .to_string(),
        ),
        (
            PathBuf::from("docs/supplier.json"),
            r#"{
              "current_version": "1.0",
              "versions": {
                "1.0": {"needs": {"OLD": {"type": "req", "title": "Old"}}},
                "2.0": {"needs": {
                  "REQ": {"type": "req", "title": "Imported", "status": "approved"},
                  "IMPL": {"type": "impl", "title": "Imported impl", "links": ["REQ"]}
                }}
              }
            }"#
            .to_string(),
        ),
    ];
    let items = importer.parse_documents(&documents).unwrap();
    assert_eq!(items.len(), 2);
    assert!(!items.iter().any(|item| item.id.name == "OLD"));
    let implementation = items
        .iter()
        .find(|item| item.id.name == "SUP--IMPL")
        .unwrap();
    assert_eq!(implementation.covers[0].name, "SUP::REQ");
    assert!(implementation.tags.contains(&"external".to_string()));
}
