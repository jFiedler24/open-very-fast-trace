use std::fs;
use std::process::Command;

#[test]
fn checks_sphinx_needs_project_and_generates_report_without_python() {
    let temp = tempfile::tempdir().unwrap();
    let docs = temp.path().join("docs");
    let src = temp.path().join("src");
    fs::create_dir_all(&docs).unwrap();
    fs::create_dir_all(&src).unwrap();
    fs::write(
        temp.path().join("Cargo.toml"),
        "[package]\nname = \"sphinx-fixture\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[lib]\npath = \"src/auth.rs\"\n",
    )
    .unwrap();
    fs::write(
        temp.path().join(".ovft.toml"),
        r#"source_dirs = ["src"]
spec_dirs = ["docs"]
source_patterns = ["*.rs"]
exclude_patterns = ["target/**", "_build/**"]
artifact_types = ["feat", "req", "impl", "utest"]
verbose = false
output_dir = "target"
sphinx_types = ["feat", "req"]
sphinx_link_types = ["links"]
"#,
    )
    .unwrap();
    fs::write(
        docs.join("requirements.rst"),
        r#".. feat:: User login
   :id: FEAT_LOGIN
   :status: approved
   :needs: req

.. req:: Validate credentials
   :id: REQ_LOGIN
   :status: approved
   :links: FEAT_LOGIN
   :needs: impl, utest

   The system shall validate credentials.
"#,
    )
    .unwrap();
    fs::write(
        src.join("auth.rs"),
        "// [impl->REQ_LOGIN]\nfn authenticate() {}\n// [utest->REQ_LOGIN]\n#[test] fn login() {}\n",
    )
    .unwrap();
    let report = temp.path().join("requirements_report.html");
    let output = Command::new(env!("CARGO_BIN_EXE_cargo-ovft"))
        .current_dir(temp.path())
        .args([
            "ovft",
            "--config",
            ".ovft.toml",
            "--check",
            "--output",
            report.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "stdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let html = fs::read_to_string(report).unwrap();
    assert!(html.contains("Validate credentials"));
    assert!(html.contains("REQ_LOGIN"));
}
