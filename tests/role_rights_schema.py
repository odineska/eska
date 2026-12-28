"""Check role-rights discovery JSON on stdin with JSON Schema Draft 2020-12."""

import json
import sys

from jsonschema import Draft202012Validator


def main():
    result = json.load(sys.stdin)["result"]
    editable = [row["name"] for row in result["rights"] if row["editable"] and result["writable"]]
    for mode in ("preview", "apply"):
        schema = result["discovery"]["requestSchemas"][mode]
        Draft202012Validator.check_schema(schema)
        validator = Draft202012Validator(schema)

        def request(changes):
            value = {"schemaVersion": 1, "changes": changes}
            value.update({key: result[key] for key in ("objectId", "roleId", "snapshot")})
            if mode == "apply":
                value["outputSnapshot"] = "reviewed-output"
            return value

        def reject(changes):
            if validator.is_valid(request(changes)):
                raise AssertionError(f"{mode} accepted {changes}")

        reject([])
        if not editable:
            if schema != {"not": {}}:
                raise AssertionError(f"{mode} must be closed without editable rights")
            reject([{"name": "Edit", "enabled": False}])
            continue

        for name in editable:
            for enabled in (False, True):
                change = {"name": name, "enabled": enabled}
                validator.validate(request([change]))
                reject([change, change])
                reject([change, {"name": name, "enabled": not enabled}])
        # Using one row omits all other names: minContains must stay zero.
        for enabled in (False, True):
            changes = [{"name": name, "enabled": enabled} for name in editable]
            validator.validate(request(changes))
            validator.validate(request(list(reversed(changes))))
    print("role-rights request schemas: OK")


if __name__ == "__main__":
    main()
