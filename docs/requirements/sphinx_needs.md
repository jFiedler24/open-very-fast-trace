## creq~sphinx-needs-native-workflow~1

**Title:** Sphinx-Needs workflow without Python

**Description:** "I want to be able to use my vscode plugin with sphinx needs and also the report and cargo without need for python."

**Needs:** feat

## feat~sphinx-needs-native-workflow~1

**Title:** Native Sphinx-Needs tracing

**Description:** Users shall be able to trace Sphinx-Needs source documents with the Cargo CLI, generated reports, and VS Code extension through the same Rust-native workflow.

**Covers:** creq~sphinx-needs-native-workflow~1
**Needs:** req

## req~sphinx-needs-source-import~1

**Title:** Import Sphinx-Needs source documents

**Description:** The tracer shall import reStructuredText and MyST need directives, local needs.json documents, needimport, needextend, metadata, links, and need parts while preserving original Sphinx-Needs IDs as source-tag aliases.

**Covers:** feat~sphinx-needs-native-workflow~1
**Needs:** dsn, impl, utest

## req~sphinx-needs-editor-workflow~1

**Title:** Sphinx-Needs VS Code workflow

**Description:** The VS Code extension shall discover Sphinx-Needs files and provide navigation, hover, CodeLens, diagnostics, tree entries, and HTML reports using the shared Rust/WASM trace result.

**Covers:** feat~sphinx-needs-native-workflow~1
**Needs:** impl

## dsn~sphinx-needs-importer~1

**Title:** Shared Sphinx-Needs importer

**Description:** A Rust importer shall parse a virtual set of source documents so filesystem tracing and WASM tracing share directive, import, extension, and alias-resolution behavior.

**Covers:** req~sphinx-needs-source-import~1
**Needs:** impl, utest
