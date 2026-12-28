# Synthetic direct-role-rights acceptance data

`synthetic.json` contains the six relevant self-authored Designer XML audit inputs
from `ai-cli-role-query-discovery-audit/evidence.json`, baseline HEAD `6de355ff`.
The unrelated DCS descriptor and payload are omitted, with the matching child removed
from Configuration.xml. The runtime fixture writes them only into its own `TestDir`.

`legacy-tools.json` is the exact captured `calls.tools.stdout`, including its LF.
The regression test compares all seventeen descriptors after the same JSON
serialization. In memory it updates three typed-add descriptions. For
`metadata.add_preview` it preserves the register dependencies, updates the kind
and owner constraints and adds the [qualified attribute branch](../qualified-attribute-prepared.json).
It also takes the description, output
and error schemas and outcomes of `project.new` from [its standalone contract](../project-new.json).
The form schema descriptor comes from the [owner projection contract](../form-schema.json).
Для `metadata.form_preview` и `metadata.form_apply` тест добавляет в памяти
только [описание раздельного чтения](../form-split-discovery.json) в `workflow.previewInput`.
The input schema of `project.new` and all other fields keep their captured values.

`contract.json` freezes the proposed three descriptors and examples. The apply
outcomes additionally classify `object_committed_refresh_required` immediately after
`property_committed_refresh_required`, because the existing shared publication path
reports the former after a committed XML write whose refresh failed.
The example request schemas additionally enforce unique right names with
Draft 2020-12 `contains` constraints, including opposite `enabled` values.

To validate an actual `metadata.role_rights` JSON response, pipe it to
`python3 tests/role_rights_schema.py` (requires the Python `jsonschema` package).
It checks preview and apply, both kinds of duplicate, distinct names and an
empty change list. A response with no editable names checks the closed schemas.

These inputs contain no production access rules or platform observations. They do
not establish effective user access or native Designer validity. Tests use no 1C
runtime, native worker or database. The backend transport stubs are Unix-only.

`legacy-responses.json` keeps stdin, stdout and exit code for five historical
role operations from the audit. The CLI byte oracle substitutes the checkout's
snapshot and preview proof. On Windows the oracle also uses the native separator
between path components. The Tools list test compares the full byte prefix
through descriptor 17. The ignored mixed-version test additionally needs
`ESKA_BASELINE_CLI` and `ESKA_BASELINE_PROJECT` pointing to the audited pair.
