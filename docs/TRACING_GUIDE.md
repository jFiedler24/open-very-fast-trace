# Requirement Tracing Patterns

This guide documents the two standard requirement tracing chains supported by OVFT and shows the correct Open Fast Trace (OFT) notation for each.

---

## Chain 1: Feature → Requirement → Design → Implementation + Unit Test

Use this chain when requirements are satisfied directly by source code.

```
feat ──needs──▸ req ──needs──▸ dsn ──needs──▸ impl
                                         └──needs──▸ utest
```

### Feature (features.md)

```markdown
## feat~user-login~1

**Title:** User login

**Description:** The system shall allow users to log in with username and password.

**Needs:** req
```

A feature only needs `req`. The requirement is the next layer down.

### Requirement (requirements.md)

```markdown
## req~validate-credentials~1

**Title:** Validate user credentials

**Description:** The system shall validate username/password against the user database.

**Covers:** feat~user-login~1

**Needs:** dsn
```

- **Covers** points up to the feature it satisfies.
- **Needs** points down — a requirement needs a design (`dsn`).

### Design (design.md)

```markdown
## dsn~credential-checker~1

**Title:** Credential checking module

**Description:** Implement a credential checker that hashes the input password and compares it to the stored hash.

**Covers:** req~validate-credentials~1

**Needs:** impl, utest
```

- **Covers** points up to the requirement.
- **Needs** `impl` (source code implementation) and `utest` (unit test).

### Implementation tag (in source code, e.g. auth.rs)

```rust
/// Validate user credentials against the database.
/// [impl->dsn~credential-checker~1]
fn check_credentials(user: &str, pass: &str) -> bool {
    // ...
}
```

### Unit test tag (in source code)

```rust
/// [utest->dsn~credential-checker~1]
#[test]
fn test_check_credentials_valid() {
    assert!(check_credentials("alice", "correct_password"));
}
```

Both `impl` and `utest` tags **cover** the design spec. The design spec declared it **needs** both, so both must be present for the chain to be defect-free.

---

## Chain 2: Feature → Requirement → Validation → Integration Test

Use this chain when requirements are verified through integration/acceptance tests defined as specification items (not direct source code coverage).

```
feat ──needs──▸ req ──needs──▸ val ──needs──▸ itest
```

### Feature (features.md)

```markdown
## feat~data-validation~1

**Title:** Validate incoming data

**Description:** The system shall validate all incoming data against defined schemas.

**Needs:** req
```

### Requirement (requirements.md)

```markdown
## req~validate-field-lengths~1

**Title:** Validate field lengths

**Description:** The system shall reject input where string fields exceed their maximum length.

**Covers:** feat~data-validation~1

**Needs:** val
```

- **Needs** `val` instead of `dsn` — this requirement is verified by a validation test requirement, not a design spec.

### Validation test requirement (validation_tests.md)

```markdown
## val~field-length-boundary~1

**Title:** Test field length boundaries

**Description:** Integration tests shall verify inputs at, below, and above the maximum field length.

**Covers:** req~validate-field-lengths~1

**Needs:** itest
```

- A `val` item is a **specification item** that describes *what* must be tested.
- It **covers** the requirement and **needs** `itest` (integration test tags in source code).

### Integration test tag (in source code, e.g. integration_tests.rs)

```rust
// [itest->val~field-length-boundary~1]
fn test_field_length_at_max() {
    // Test that a field at exactly max length is accepted
}

// [itest->val~field-length-boundary~1]
fn test_field_length_above_max() {
    // Test that a field exceeding max length is rejected
}
```

Multiple test functions can cover the same `val` item.

---

## Quick Reference

| Layer | Artifact Type | Covers (points up) | Needs (points down) |
|-------|--------------|--------------------|--------------------|
| Feature | `feat` | — | `req` |
| Requirement | `req` | `feat` | `dsn` or `val` |
| Design | `dsn` | `req` | `impl`, `utest` |
| Validation | `val` | `req` | `itest` |
| Implementation | `impl` | `dsn` | — (source tag) |
| Unit test | `utest` | `dsn` | — (source tag) |
| Integration test | `itest` | `val` | — (source tag) |

### Rules

1. **Covers points up.** A child item lists its parent in `Covers:`.
2. **Needs points down.** A parent item lists the artifact type(s) it requires in `Needs:`.
3. **Source tags are leaf nodes.** `impl`, `utest`, and `itest` appear only as tags in source code — they don't have their own markdown spec files.
4. **One Needs per role.** A `req` should need either `dsn` (implementation chain) or `val` (validation chain), not both, unless the requirement genuinely demands both paths.
5. **Custom types must be registered.** Add any custom artifact types (like `val`) to `artifact_types` in `.ovft.toml`.

### Tag Syntax in Source Code

**Full tag** — the tag declares its own type and what it covers:
```
[impl->dsn~credential-checker~1]
[itest->val~field-length-boundary~1]
```

**Short tag** — the covered item is listed first, with the tag type after the colon:
```
[[dsn~credential-checker~1:impl]]
[[val~field-length-boundary~1:itest]]
```

Both forms are equivalent. Place them in comments appropriate for the language (`//`, `#`, `--`, etc.).

**Alias tag** — an item can declare short external IDs (ticket keys, DOORS IDs) and tags can reference them instead of the full ID:
```markdown
## req~alias-id-resolution~1

**Aliases:** OVFT-42
```
```
[impl->OVFT-42]
```
Aliases resolve case-insensitively and always point at the newest revision of the item. An alias that matches nothing is reported as orphaned coverage, like any other broken reference.

---

## Release Notes from Requirements

`cargo ovft release-notes` compares the current coverage against a git ref (default: the most recent tag) and summarizes every requirement that became covered since then as markdown:

```bash
cargo ovft release-notes                     # since latest tag, to stdout
cargo ovft release-notes --from v0.1.0       # explicit baseline
cargo ovft release-notes -o RELEASE_NOTES.md # write to file
```

The artifact types included are configurable via `release_note_types` in `.ovft.toml` (default: `["feat", "req"]`). Wire it into your release pipeline, e.g. on tag push:

```yaml
- run: cargo ovft release-notes --from ${{ github.event.release.tag_name }}~1 -o notes.md
```

---

## Readability Features

- The HTML report leads with each item's human-readable title, shows the full ID and aliases as badges, summarizes coverage per artifact type and per item status, and offers a filter bar (text, artifact type, item status, coverage). Item details collapse/expand, a sortable table view lists every item, and inline SVG charts (coverage donut, per-type bars, defect breakdown) plus traceability graphs (artifact-type flow and an item-level graph whose nodes link back to the item cards) render offline with no JavaScript libraries. A Mermaid flowchart of the graph can be copied from the report or exported with `cargo ovft --mermaid [FILE]`.
- Plain-text reports for terminals and CI logs come in four verbosity levels: `cargo ovft -f text` (one-line verdict), `-v` (coverage summary, including one row per item status), `-vv` (plus defects), `-vvv` (plus every item and its links). Filter with `--wanted-types req,dsn` and `--status approved`.
- The VS Code extension hides lines that contain only coverage tags, showing a small inline badge instead (the raw line reappears while the cursor is on it). Toggle with the `OVFT: Toggle Tag Visibility` command or the `ovft.hideTags` setting.

---

## Status-Aware Coverage

Every specification item carries a status (`draft`, `proposed`, `approved`, `rejected`, set in the spec with `**Status:** draft`; items default to `approved`). Coverage statistics and `cargo ovft --check` respect it:

- Items with a **counted** status (default: `proposed`, `approved`) contribute fully to the headline coverage figures.
- Items with an **excluded** status (default: `draft`, `rejected`) stay visible in the reports — with a per-status overview row and a "not counted" badge on the item — but do not lower the coverage percentage, the per-artifact-type coverage, or fail the check.
- Both report formats summarize coverage per status: items, covered, percentage, and whether the status counts.

Configure the behavior in `.ovft.toml`:

```toml
# Statuses whose items count toward headline coverage statistics
[status]
count = ["proposed", "approved"]

# Whether defects of a status fail `cargo ovft --check`
# (statuses not listed default to "fail")
[status.check]
draft = "ignore"
proposed = "fail"
approved = "fail"
rejected = "ignore"
```

With this configuration a declined requirement or an unfinished draft can live in the specs without breaking CI: `cargo ovft --check` exits non-zero only when a defect violates the policy, and reports excluded defects as informational.

---

## Writing Readable Requirement Documents

Headings like `## req~validate-credentials~1` are precise but hard to scan.
Three mechanisms keep documents readable without giving up stable IDs:

### 1. Human heading + ID on its own line (recommended)

The heading does not have to carry the ID. Put a human-readable heading and
the ID in backticks on the line directly below — the heading becomes the
item's title:

```markdown
## Validate user credentials

`req~validate-credentials~1`

**Description:** The system shall validate username/password against the user database.

**Covers:** feat~user-login~1
**Needs:** dsn
```

The backtick ID line must stand alone (no other text). Inline mentions like
``[`req~x~1`](other.md)`` in prose are cross-references, not definitions, so
an item is still defined exactly once.

### 2. The `**Title:**` field

When the heading does carry the ID, declare the readable name explicitly —
reports, release notes and the VS Code tree lead with the title and render
the machine ID as a secondary badge:

```markdown
## req~validate-credentials~1

**Title:** Validate user credentials
```

Without a title, it is derived from the ID name
(`req~validate-credentials~1` → "Validate credentials").

### 3. Aliases for short tags in code

Declare ticket keys or customer references on the item and use them as tag
targets instead of the full ID:

```markdown
**Aliases:** AUTH-42, JIRA-1007
```

```rust
// [impl->AUTH-42]   resolves to req~validate-credentials~1
```

Aliases resolve case-insensitively to the newest revision. In VS Code, tag
lines are hidden by default and shown as a subtle badge (toggle with
**OVFT: Toggle Tag Visibility**), so tags stay out of the reader's way even
in prose-heavy documents.

---

## ReqIF Interchange

Exchange with DOORS/Polarion-style tools via the OMG ReqIF format (ReqIF 1.0.1/1.1/1.2 and the pre-OMG RIF 1.1a/1.2 dialect are accepted; zipped .reqifz/.rifz containers are unpacked transparently):

```bash
# Import a customer spec: generates a markdown document with items,
# aliases (ReqIF identifiers) and covers links from relations
cargo ovft reqif import customer.reqif --out docs/requirements/customer.md

# Map the customer's type names onto your artifact types
cargo ovft reqif import customer.reqif --map "Customer Requirement=creq,Requirement=req"

# Map relation types to link direction (default: source covers target)
cargo ovft reqif import customer.reqif --map-relation "satisfies=covers,satisfied-by=covered-by,depends-on=ignore"

# Export your items + trace links back to ReqIF (a ReqIF 1.1 document
# with a module structure, i.e. one specification containing all objects
# in report order, ready for DOORS/Polarion import)
cargo ovft reqif export --out trace.reqif
```

Canonical IDs of imported items derive from the stable ReqIF identifier (kept as an alias), so re-importing after the customer renames a heading does not break existing coverage tags. Attributes beyond the requirement text (Status, Priority, enumerations, …) are preserved as named item attributes and round-trip through both markdown and ReqIF export. Imported files are marked as generated — treat the ReqIF side as the source of truth for those items and re-import on change. Export is lossless for OVFT itself: re-importing an export yields the same canonical IDs, links, and attributes.

---

## Sphinx-Needs (Rust-native, no Python)

OVFT reads Sphinx-Needs source documents directly. Keep the existing `.rst` or MyST `.md` files as the source of truth; a Sphinx build is not required for `cargo ovft`, `cargo ovft --check`, HTML/text/Mermaid reports, or the VS Code extension.

```rst
.. feat:: User login
   :id: FEAT_LOGIN
   :status: approved
   :needs: req

.. req:: Validate credentials
   :id: REQ_LOGIN
   :links: FEAT_LOGIN
   :needs: impl, utest
   :tags: security;authentication

   The system shall validate user credentials.
```

```rust
// Sphinx-Needs IDs work as aliases in normal OVFT source tags:
// [impl->REQ_LOGIN]
fn validate_credentials() {}

// [utest->REQ_LOGIN]
#[test]
fn rejects_invalid_credentials() {}
```

MyST directives use the same options:

````markdown
```{spec} Credential validation design
:id: SPEC_LOGIN
:status: approved
:links: REQ_LOGIN

Use the platform credential store.
```
````

The canonical OVFT ID of `REQ_001` in a `req` directive is `req~REQ_001~1`; the original `REQ_001` remains an alias, so reports show both and source tags can use either form. Namespaced IDs such as `supplier::REQ_001` are also accepted as aliases. Needs without an explicit ID receive a deterministic title-based ID. `title_from_content`, `delete`, custom options, tags, statuses, need parts, and all configured link options are preserved. Sphinx statuses are retained in `sphinx_status`; OVFT maps them to its four status policies (`open` is `proposed`, while unknown implemented/closed-style statuses default to `approved`).

`:needs:` is the OVFT coverage contract inside a Sphinx-Needs directive. Sphinx `:links:` and other configured link options create trace edges. Presentation options such as `layout`, `style`, `collapse`, and `hide` are preserved as attributes.

### Configuration and custom types

```toml
spec_dirs = ["docs"]

# Include the built-in names you use plus project-specific directives.
sphinx_types = ["req", "spec", "impl", "test", "feature", "safety"]
sphinx_link_types = ["links", "blocks", "parent_needs", "satisfies", "verifies", "satisfied_by"]
sphinx_reverse_link_types = ["satisfied_by"]
exclude_patterns = ["target/**", "_build/**", "**/fixtures/**"]
```

Qualified directives such as `.. need:safety::` and `{need:safety}` always work. A bare custom directive is recognized when its name is in `sphinx_types` or it has an explicit `:id:`. Options ending in `_needs` or `_links` are treated as link fields automatically. Add custom artifact types to `artifact_types` as usual when they participate in `:needs:` coverage.

Fields in `sphinx_reverse_link_types` point from the declared need to its covering item. For example, S-CORE `:satisfied_by: COMP_1` on `REQ_1` becomes `COMP_1 → REQ_1`; typical reverse fields also include `approved_by`, `supported_by`, and `mitigated_by`. List these fields in both Sphinx link settings. Specification `exclude_patterns` are matched relative to each specification root and against the full path, so generated files and test fixtures can be excluded from tracing.

### needextend and needimport

`needextend` supports replacement (`:status:`), append (`:+tags:`), and removal (`:-links:`), including `extend_priority`. Selectors can be need IDs, `<need-id>`, `c.this_doc()`, common `and`/`or` combinations, field comparisons, and membership tests such as `"safety" in tags`. Filters are evaluated by the Rust importer against the needs as written.

Local `needimport` and standalone `needs.json` files support `current_version`/version selection, `ids`, `filter`, `id_prefix`, `namespace`, additional tags, internal prefixed links, and stated parts:

```rst
.. needimport:: supplier/needs.json
   :version: 2.0
   :namespace: SUP
   :tags: external
```

Imported paths resolve relative to the containing document. In VS Code the same virtual document set is passed to WASM, so local imports work there too. Mirror remote imports to a local JSON file for native tracing. `_build` directories are excluded to avoid importing generated JSON twice.

OVFT does not execute Python, Jinja, dynamic functions, templates, Sphinx services, or rendering directives such as `needtable`, `needflow`, `needgantt`, and `needuml`. Their source options/content remain available as attributes, while OVFT's HTML report, trace graphs, Mermaid export, filters, and VS Code tree provide the native traceability views. Projects that need Sphinx-rendered documentation can still run Sphinx separately; OVFT does not replace that build.

---

## Configuration (.ovft.toml)

Ensure your config includes all artifact types used in your chains:

```toml
artifact_types = [
    "feat", "req", "dsn", "impl", "utest",
    "val", "itest", "stest",
]
```

And that both spec and source directories are listed:

```toml
spec_dirs = ["docs/requirements"]
source_dirs = ["src", "tests"]
```

`spec_dirs` are scanned recursively for OFT Markdown, Sphinx-Needs `.rst`/MyST documents, and `needs.json` files. `source_dirs` are scanned recursively for source files matching `source_patterns`.

Status-based coverage and check policy are configured in the `[status]` section — see [Status-Aware Coverage](#status-aware-coverage).
