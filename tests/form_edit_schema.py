"""Validate the JSON output of metadata form-schema on stdin with jsonschema (Draft 2020-12)."""

import json
from pathlib import Path
import sys

from jsonschema import Draft202012Validator


def main():
    result = json.load(sys.stdin)["result"]
    schema = result["requestSchemas"]["form-edit"]
    Draft202012Validator.check_schema(schema)
    validator = Draft202012Validator(schema)
    fixtures = Path(__file__).resolve().parents[1] / "crates/eska-project/tests/fixtures"
    examples = json.loads((fixtures / "form-operations.json").read_text(encoding="utf-8"))
    by_kind = {op["kind"]: op for op in examples}
    branches = schema["$defs"]["formOperation"]["oneOf"]
    required = {branch["properties"]["kind"]["const"]: branch["required"] for branch in branches}
    if sorted(required) != sorted(by_kind) or len(branches) != len(examples):
        raise AssertionError(sorted(required))

    def envelope(*operations):
        return {"schemaVersion": 1, "request": {
            "form": result["form"], "snapshot": result["snapshot"], "operations": list(operations),
        }}

    def reject(value):
        if validator.is_valid(value):
            raise AssertionError(f"unexpectedly accepted {value}")

    # These are independent wire examples, not a batch or a plan for the inspected form.
    validator.validate(envelope())
    for op in examples:
        validator.validate(envelope(op))
        reject(envelope(dict(op, unknown=True)))
        for field in op:
            reject(envelope({**op, field: 0.25}))
            omitted = {key: value for key, value in op.items() if key != field}
            if field in required[op["kind"]]:
                reject(envelope(omitted))
            else:
                validator.validate(envelope(omitted))

    # CLI, RPC and Tools share the semantic request, not their outer transport envelopes.
    reject(dict(envelope(), schemaVersion=2))
    reject(dict(envelope(), prepared={}))
    reject({"request": envelope()})
    reject({"schemaVersion": 1, "request": dict(envelope()["request"], unknown=True)})
    reject(envelope({"kind": "unknown"}))
    validator.validate(envelope(dict(by_kind["setEvent"], handler=None)))
    event = dict(by_kind["setEvent"], requireExisting=True)
    validator.validate(envelope(event))
    validator.validate(envelope(dict(event, event="OnCreateAtServer")))
    validator.validate(envelope(dict(event, requireExisting=False, handler=None)))
    reject(envelope({key: value for key, value in event.items() if key != "handler"}))
    for handler in [None, "", 1]:
        reject(envelope(dict(event, handler=handler)))
    for flag in [None, "true", 1]:
        reject(envelope(dict(event, requireExisting=flag)))
    reject(envelope(dict(event, event="ImaginaryEvent")))
    reject(envelope(dict(event, target={"kind": "element", "id": 1})))
    reject(envelope(dict(event, module="other/Module.bsl")))
    validator.validate(envelope(dict(by_kind["addDefinition"], parent=None, table=None)))
    reject(envelope(dict(by_kind["addElement"], element={"kind": "InputField", "name": "A", "id": 3})))
    use = by_kind["setUseAlways"]
    validator.validate(envelope(dict(use, path="Объект.Клиент")))
    reject(envelope(dict(use, enabled="false")))
    reject(envelope({"kind": "setUseAlways", "path": use["path"]}))
    for kind in ("addChoiceLink", "removeChoiceLink"):
        reject(envelope(use, by_kind[kind]))
    validator.validate(envelope(use, by_kind["setChoiceLinkSource"]))
    reject(envelope(dict(by_kind["removeChoiceLink"], source="Object.One")))
    reject(envelope(dict(by_kind["renameAttribute"], target={"kind": "root"})))

    group = by_kind["groupElements"]
    validator.validate(envelope(dict(group, group="Vertical")))
    reject(envelope(dict(group, group="horizontal")))
    for targets in ([], [1, 2], [{"kind": "root"}, group["targets"][0]],
                    group["targets"][:1], [group["targets"][0]] * 2):
        reject(envelope(dict(group, targets=targets)))
    for kind in ("copyElements", "moveElements", "ungroupElements"):
        reject(envelope(dict(by_kind[kind], targets=[])))
    paste = by_kind["pasteElements"]
    validator.validate(envelope(dict(paste, bindings={}, before=3)))
    reject(envelope(dict(paste, fragment={"xml": paste["fragment"]})))
    reject(envelope(dict(paste, parent={"kind": "root", "id": 1})))
    reject(envelope(dict(paste, before=2**63)))
    for bindings in (None, {"events": {}}, {"handlers": {"OnOpen": False}}, {"data": []}):
        reject(envelope(dict(paste, bindings=bindings)))

    print(f"Draft 2020-12 OK ({len(examples)} operations)")


if __name__ == "__main__":
    main()
