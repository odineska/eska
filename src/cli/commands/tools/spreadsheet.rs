//! Spreadsheet tools expose bounded semantic queries and the same reviewed writes as Explorer.
use serde_json::{Value, json};

pub(super) const READ: &str = "metadata.spreadsheet_read";
pub(super) const PREVIEW: &str = "metadata.spreadsheet_preview";
pub(super) const APPLY: &str = "metadata.spreadsheet_apply";
pub(super) const CREATE_PREVIEW: &str = "metadata.spreadsheet_create_preview";
pub(super) const CREATE_APPLY: &str = "metadata.spreadsheet_create_apply";

pub(super) fn handles(name: &str) -> bool {
    matches!(name, READ | PREVIEW | APPLY | CREATE_PREVIEW | CREATE_APPLY)
}

use eska_presentation::arguments::project::metadata::{
    spreadsheet_read_schema, spreadsheet_static_schema,
};
fn snapshot() -> Value {
    json!({"type":"string","pattern":"^[a-f0-9]{64}$"})
}

pub(super) fn describe(name: &str, descriptor: &mut Value) {
    if matches!(name, CREATE_PREVIEW | CREATE_APPLY) {
        describe_creation(name, descriptor);
        return;
    }
    if name == READ {
        descriptor["inputSchema"]["properties"]["request"] = spreadsheet_read_schema();
        descriptor["outputSchema"] = json!({"type":"object","required":["schema_version","result"],
            "properties":{"schema_version":{"const":1},"result":{"type":"object",
              "required":["objectId","snapshot","writable","formatWritable","view","paths"],
              "properties":{"objectId":{"type":"string"},"snapshot":snapshot(),
                "writable":{"type":"boolean"},"formatWritable":{"type":"boolean"},"insertWritable":{"type":"boolean"},"styleWritable":{"type":"boolean"},"geometryWritable":{"type":"boolean"},"regionsWritable":{"type":"boolean"},"drawingsWritable":{"type":"boolean"},
                "view":{"enum":["overview","areas","parameters","cells","drawings","columns","rows","merges","formats","fonts","lines","pictures","references","diagnostics"]},"paths":{"type":"array"},
                "items":{"type":"array"},"nextOffset":{"type":["integer","null"]},"scanComplete":{"type":"boolean"},"dynamicReferencesUnknown":{"const":true},"scanScope":{"const":"modulesMentioningTemplate"},"scannedModules":{"type":"integer"},"skippedModules":{"type":"integer"},"scanBounded":{"type":"boolean"},
                "total":{"type":"integer"},"formats":{"type":"array"}}}}});
    } else {
        descriptor["inputSchema"]["properties"]["request"] =
            spreadsheet_static_schema(name == APPLY);
        descriptor["outputSchema"] = json!({"type":"object","required":["schema_version","result"],
          "properties":{"schema_version":{"const":1},"result":{"type":"object",
            "required":["objectId","operation","snapshot","outputSnapshot","resultSnapshot","changed","paths"],
            "allOf":[
              {"if":{"properties":{"operation":{"const":"insertCells"}}},"then":{"required":["cells","inserted"]}},
              {"if":{"properties":{"operation":{"const":"defineDrawings"}}},"then":{"required":["pictureIds","drawingIds","addedPictures","addedDrawings","addedNames"]}},
              {"if":{"properties":{"operation":{"const":"editRegions"}}},"then":{"required":["addedAreas","removedAreas","merged","unmerged"]}},
              {"if":{"properties":{"operation":{"const":"configureGeometry"}}},"then":{"required":["columnSetIds","changedColumnRecords","changedRows","defaultChanged"]}},
              {"if":{"properties":{"operation":{"const":"defineStyles"}}},"then":{"required":["fontIds","lineIds","formatIds","addedFonts","addedLines","addedFormats"]}},
              {"if":{"properties":{"operation":{"enum":["text","format"]}}},"then":{"required":["cell","before","after"]}}],
            "properties":{"objectId":{"type":"string"},"operation":{"enum":["text","format","insertCells","defineStyles","configureGeometry","editRegions","defineDrawings"]},"columnSetIds":{"type":"object"},"changedColumnRecords":{"type":"integer"},"changedRows":{"type":"integer"},"defaultChanged":{"type":"boolean"},"fontIds":{"type":"object"},"lineIds":{"type":"object"},"formatIds":{"type":"object"},"cells":{"type":"array"},"inserted":{"type":"integer"},
              "cell":{"type":"object"},"snapshot":snapshot(),"outputSnapshot":snapshot(),
              "resultSnapshot":snapshot(),"changed":{"type":"boolean"},"paths":{"type":"array"}}}}});
        descriptor["workflow"] = json!({
          "version":2,"backendNegotiated":false,"sameProject":true,
          "previewTool":PREVIEW,"applyTool":APPLY,
          "previewInput":{"field":"request","schemaFrom":{"tool":READ,"pointer":"/result/requestSchemas/preview"},"snapshots":[{"from":"/result/snapshot","to":"/snapshot"}],"cellStateFrom":READ},
          "applyInput":{"field":"request","source":"originalPreviewInput","pointer":"/request","schemaFrom":{"tool":READ,"pointer":"/result/requestSchemas/apply"},"copyFromPreviewResponse":[{"from":"/result/outputSnapshot","to":"/outputSnapshot"}]},
          "applyGuard":{"flag":"--allow-write","approval":"callerRequired","requireChanged":true}
        });
    }
    descriptor["outputSchema"]["$schema"] = json!("https://json-schema.org/draft/2020-12/schema");
    descriptor["errorSchema"] = super::workflow::error_schema();
    descriptor["limits"] = json!({"stdinBytes":super::LIMIT,"backendInputField":"request",
        "backendInputBytes":eska_presentation::arguments::project::metadata::REQUEST_LIMIT_BYTES,
        "backendOutputBytesPerStream":super::POLICY.output_limit,"backendTimeoutSeconds":super::POLICY.timeout.as_secs(),
        "backendCancellationGraceSeconds":super::POLICY.cancellation_grace.as_secs()});
    let apply = name == APPLY;
    let mut errors = Vec::new();
    if apply {
        errors.extend([
            json!({"when":{"/error/details/writeOutcomeUnknown":true},"writeOutcome":"unknown","nextAction":"inspectState"}),
            json!({"when":{"/error/kind":"object_committed_refresh_required"},"writeOutcome":"committed","nextAction":"refreshState"}),
            json!({"when":{"/error/kind":"write_flag_required"},"writeOutcome":"rejected","nextAction":"obtainApproval"}),
        ]);
    }
    let rejected = if apply { "rejected" } else { "notWritten" };
    for (kind, action) in [
        ("property_conflict", "refreshAndReview"),
        ("property_read_only", "stop"),
        ("object_invalid", "checkInput"),
        ("object_unsupported", "stop"),
        ("component_incompatible", "checkComponent"),
    ] {
        errors
            .push(json!({"when":{"/error/kind":kind},"writeOutcome":rejected,"nextAction":action}));
    }
    descriptor["outcomes"] = json!({"automaticRetry":false,
        "success":{"writeOutcome":if apply {"applied"} else {"notWritten"},"nextAction":if apply {"refreshState"} else if name==PREVIEW {"reviewPreview"} else {"reviewState"}},
        "errors":errors,
        "fallback":{"writeOutcome":if apply {"unknown"} else {"notWritten"},"nextAction":if apply {"inspectState"} else {"stop"}}});
}

fn valid_reference_page(request: &Value, result: &Value) -> bool {
    let Some((kind, name)) = request["query"].as_str().and_then(|q| q.split_once(':')) else {
        return false;
    };
    result["kind"] == kind
        && result["name"] == name
        && result["offset"].as_u64() == Some(request["offset"].as_u64().unwrap_or(0))
        && result["scanScope"] == "modulesMentioningTemplate"
        && result["dynamicReferencesUnknown"] == true
        && result["scanComplete"].is_boolean()
        && result["scanBounded"].is_boolean()
        && ["scannedModules", "skippedModules", "scannedBytes"]
            .into_iter()
            .all(|k| result[k].is_u64())
        && result["items"].as_array().is_some_and(|hits| {
            hits.iter().all(|hit| {
                hit["relativePath"]
                    .as_str()
                    .is_some_and(|path| !path.is_empty())
                    && digest(&hit["sourceSnapshot"])
                    && hit["line"].is_u64()
                    && hit["column"]
                        .as_u64()
                        .zip(hit["endColumn"].as_u64())
                        .is_some_and(|(start, end)| start < end)
                    && matches!(
                        hit["confidence"].as_str(),
                        Some("explicitTemplate" | "candidate")
                    )
                    && hit["syntax"].is_string()
            })
        })
}

// A bounded page must identify the requested cursor as well as the view.
fn valid_page(request: &Value, result: &Value) -> bool {
    let offset = request["offset"].as_u64().unwrap_or(0);
    let limit = request["limit"].as_u64().unwrap_or(64);
    let Some(total) = result["total"].as_u64() else {
        return false;
    };
    let Some(items) = result["items"].as_array() else {
        return false;
    };
    let count = items.len() as u64;
    let Some(end) = offset.checked_add(count) else {
        return false;
    };
    if result["offset"].as_u64() != Some(offset)
        || count > limit
        || count != total.saturating_sub(offset).min(limit)
    {
        return false;
    }
    match result.get("nextOffset") {
        Some(next) if end < total => next.as_u64() == Some(end),
        Some(next) => next.is_null(),
        None => false,
    }
}

fn valid_edit_receipt(result: &Value) -> bool {
    let Some(changed) = result["changed"].as_bool() else {
        return false;
    };
    result["paths"]
        .as_array()
        .is_some_and(|paths| paths.len() == usize::from(changed))
        && changed == (result["resultSnapshot"] != result["snapshot"])
}

fn digest(value: &Value) -> bool {
    value.as_str().is_some_and(|v| {
        v.len() == 64
            && v.bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    })
}
pub(super) fn valid_response(name: &str, response: &Value, input: &Value) -> bool {
    if let Some(failure) = response.get("error") {
        return failure["kind"].is_string() && failure["details"].is_object()
            || failure["code"].is_i64() && failure["message"].is_string();
    }
    if matches!(name, CREATE_PREVIEW | CREATE_APPLY) {
        return valid_creation(name, response, input);
    }
    let request = &input["request"];
    let result = &response["result"];
    if result["objectId"] != request["objectId"]
        || !digest(&result["snapshot"])
        || request
            .get("snapshot")
            .is_some_and(|snapshot| snapshot != &result["snapshot"])
        || !result["paths"].is_array()
    {
        return false;
    }
    if name == READ {
        if result["view"] != request["view"]
            || !result["writable"].is_boolean()
            || !result["formatWritable"].is_boolean()
        {
            return false;
        }
        if request["view"] == "overview" {
            return result["rowCount"].is_u64()
                && result["columnCount"].is_u64()
                && result["requestSchemas"].is_object();
        }
        if request["view"] == "diagnostics"
            && (!result["complete"].is_boolean()
                || result["projectionOnly"] != true
                || result["errors"]
                    .as_u64()
                    .zip(result["warnings"].as_u64())
                    .is_none_or(|(e, w)| e.checked_add(w) != result["total"].as_u64()))
        {
            return false;
        }
        if request["view"] == "references" && !valid_reference_page(request, result) {
            return false;
        }
        return valid_page(request, result);
    }
    if result["operation"] != request["operation"]
        || (request["operation"] != "insertCells" && result["cell"] != request["cell"])
        || !digest(&result["outputSnapshot"])
        || !digest(&result["resultSnapshot"])
        || !valid_edit_receipt(result)
        || name == APPLY && result["outputSnapshot"] != request["outputSnapshot"]
    {
        return false;
    }
    if request["operation"] == "defineDrawings" {
        return valid_drawings_response(request, result);
    }
    if request["operation"] == "editRegions" {
        return valid_regions_response(request, result);
    }
    if request["operation"] == "configureGeometry" {
        return valid_geometry_response(request, result);
    }
    if request["operation"] == "defineStyles" {
        return valid_style_response(request, result);
    }
    if request["operation"] == "insertCells" {
        return request["cells"]
            .as_array()
            .zip(result["cells"].as_array())
            .is_some_and(|(requested, actual)| {
                requested.len() == actual.len()
                    && result["inserted"] == requested.len()
                    && requested
                        .iter()
                        .zip(actual)
                        .all(|(r, a)| r["row"] == a["row"] && r["column"] == a["column"])
            })
            && result["changed"] == true;
    }
    if request["operation"] == "text" {
        return result["before"].is_string() && result["after"] == request["text"];
    }
    request["patch"].as_object().is_some_and(|patch| {
        patch.iter().all(|(key, value)| {
            if key == "horizontalAlignment" {
                result["after"][key] == *value
            } else {
                result["after"][key]
                    .as_str()
                    .zip(value.as_str())
                    .is_some_and(|(a, b)| a.eq_ignore_ascii_case(b))
            }
        })
    }) && result["before"].is_object()
}

fn valid_drawings_response(request: &Value, result: &Value) -> bool {
    let Some(pictures) = request["drawings"]["pictures"].as_array() else {
        return false;
    };
    let Some(drawings) = request["drawings"]["drawings"].as_array() else {
        return false;
    };
    let Some(picture_ids) = result["pictureIds"].as_object() else {
        return false;
    };
    let Some(drawing_ids) = result["drawingIds"].as_object() else {
        return false;
    };
    let maps = [(pictures, picture_ids), (drawings, drawing_ids)];
    if !maps.into_iter().all(|(req, ids)| {
        req.len() == ids.len()
            && req.iter().all(|r| {
                r["key"].as_str().is_some_and(|key| {
                    ids.get(key)
                        .and_then(Value::as_u64)
                        .is_some_and(|id| id > 0 && id <= 20_000)
                })
            })
    }) {
        return false;
    }
    let Some(added) = result["addedPictures"].as_u64() else {
        return false;
    };
    let names = drawings
        .iter()
        .map(|d| d["names"].as_array().map_or(0, Vec::len))
        .sum::<usize>();
    added <= pictures.len() as u64
        && result["addedDrawings"] == drawings.len()
        && result["addedNames"] == names
        && result["changed"] == (added > 0 || !drawings.is_empty())
        && result["paths"]
            .as_array()
            .is_some_and(|p| p.len() == usize::from(added > 0 || !drawings.is_empty()))
}
fn valid_regions_response(request: &Value, result: &Value) -> bool {
    [
        ("areas", "addedAreas"),
        ("removeAreas", "removedAreas"),
        ("merges", "merged"),
        ("unmerge", "unmerged"),
    ]
    .into_iter()
    .all(|(input, output)| {
        request["regions"][input]
            .as_array()
            .is_some_and(|v| result[output] == v.len())
    }) && result["changed"] == true
        && result["paths"].as_array().is_some_and(|v| v.len() == 1)
}
fn valid_geometry_response(request: &Value, result: &Value) -> bool {
    let Some(sets) = request["geometry"]["columnSets"].as_array() else {
        return false;
    };
    let Some(rows) = request["geometry"]["rows"].as_array() else {
        return false;
    };
    let Some(ids) = result["columnSetIds"].as_object() else {
        return false;
    };
    let keys: Vec<_> = sets
        .iter()
        .filter_map(|set| set["target"]["create"].as_str())
        .collect();
    if ids.len() != keys.len()
        || !keys.iter().all(|key| {
            ids.get(*key)
                .and_then(Value::as_str)
                .is_some_and(|id| id.len() == 36)
        })
    {
        return false;
    }
    let Some((cols, changed_rows)) = result["changedColumnRecords"]
        .as_u64()
        .zip(result["changedRows"].as_u64())
    else {
        return false;
    };
    let Some(default) = result["defaultChanged"].as_bool() else {
        return false;
    };
    let max_cols = sets
        .iter()
        .map(|s| s["columns"].as_array().map_or(0, Vec::len) + 1)
        .sum::<usize>();
    cols <= max_cols as u64
        && changed_rows <= rows.len() as u64
        && result["changed"] == (cols != 0 || changed_rows != 0 || default)
        && result["paths"]
            .as_array()
            .is_some_and(|p| p.len() == usize::from(cols != 0 || changed_rows != 0 || default))
}
fn valid_style_response(request: &Value, result: &Value) -> bool {
    let mut added = 0_u64;
    for (input, ids, count) in [
        ("fonts", "fontIds", "addedFonts"),
        ("lines", "lineIds", "addedLines"),
        ("formats", "formatIds", "addedFormats"),
    ] {
        let Some((requested, mapping)) = request["styles"][input]
            .as_array()
            .zip(result[ids].as_object())
        else {
            return false;
        };
        let Some(value) = result[count].as_u64() else {
            return false;
        };
        if requested.len() != mapping.len()
            || value > requested.len() as u64
            || !requested.iter().all(|item| {
                item["key"]
                    .as_str()
                    .is_some_and(|key| mapping.get(key).is_some_and(Value::is_u64))
            })
        {
            return false;
        }
        added += value;
    }
    result["changed"] == (added > 0)
        && result["paths"]
            .as_array()
            .is_some_and(|paths| paths.len() == usize::from(added > 0))
}

fn describe_creation(name: &str, descriptor: &mut Value) {
    let apply = name == CREATE_APPLY;
    let mut schema = json!({"type":"object","additionalProperties":false,
        "required":["schemaVersion","spec"],"properties":{
        "schemaVersion":{"const":1},"spec":{"type":"object","additionalProperties":false,
        "required":["name","rows","columns","language"],"properties":{
        "name":{"type":"string","minLength":1},"parent":{"type":["string","null"]},
        "rows":{"type":"integer","minimum":0,"maximum":100_000},
        "columns":{"type":"integer","minimum":1,"maximum":4096},"language":{"const":"ru"}}}}});
    if apply {
        schema["required"]
            .as_array_mut()
            .expect("array")
            .push(json!("prepared"));
        schema["properties"]["prepared"] = json!({"type":"object","required":["request","sourceSnapshot","identities","expectedOutputSnapshot"]});
    }
    descriptor["inputSchema"]["properties"]["request"] = schema;
    descriptor["outputSchema"] = json!({"type":"object","required":["schema_version","result"],"properties":{"schema_version":{"const":1},"result":{"type":"object","required":["schemaVersion","objectId","changed","spec",if apply {"snapshot"} else {"prepared"}]}}});
    descriptor["workflow"] = json!({"version":2,"backendNegotiated":false,"sameProject":true,
      "previewTool":CREATE_PREVIEW,"applyTool":CREATE_APPLY,
      "previewInput":{"field":"request","schemaFrom":{"tool":CREATE_PREVIEW,"pointer":"/inputSchema/properties/request"}},
      "applyInput":{"field":"request","source":"originalPreviewInput","copyFromPreviewResponse":[{"from":"/result/prepared","to":"/prepared"}]},
      "applyGuard":{"flag":"--allow-write","approval":"callerRequired","requireChanged":true}});
    descriptor["errorSchema"] = super::workflow::error_schema();
    descriptor["outcomes"] = json!({"automaticRetry":false,
        "success":{"writeOutcome":if apply {"applied"} else {"notWritten"},"nextAction":if apply {"refreshState"} else {"reviewPreview"}},
        "errors":[{"when":{"/error/details/writeOutcomeUnknown":true},"writeOutcome":"unknown","nextAction":"inspectState"},
        {"when":{"/error/kind":"object_committed_refresh_required"},"writeOutcome":"committed","nextAction":"refreshState"},
        {"when":{"/error/kind":"property_conflict"},"writeOutcome":"rejected","nextAction":"refreshAndReview"}],
        "fallback":{"writeOutcome":if apply {"unknown"} else {"notWritten"},"nextAction":if apply {"inspectState"} else {"stop"}}});
}

fn valid_creation(name: &str, response: &Value, input: &Value) -> bool {
    let result = &response["result"];
    let spec = &input["request"]["spec"];
    let actual = &result["spec"];
    if result["schemaVersion"] != 1
        || result["changed"] != true
        || !result["objectId"].is_string()
        || ["name", "parent", "rows", "columns", "language"]
            .iter()
            .any(|key| actual[*key] != spec[*key])
    {
        return false;
    }
    if name == CREATE_APPLY {
        digest(&result["snapshot"])
            && result["snapshot"] == input["request"]["prepared"]["expectedOutputSnapshot"]
    } else {
        result["valid"] == true
            && result["files"].is_array()
            && result["prepared"]["identities"].is_object()
            && digest(&result["prepared"]["sourceSnapshot"])
            && digest(&result["prepared"]["expectedOutputSnapshot"])
            && result["prepared"]["request"]["name"] == spec["name"]
            && result["prepared"]["request"]["parent"] == spec["parent"]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spreadsheet_pages_cannot_repeat_or_skip_the_requested_cursor() {
        let request = json!({"offset":2,"limit":2});
        let valid = json!({"offset":2,"nextOffset":4,"total":5,"items":[{},{}]});
        assert!(valid_page(&request, &valid));
        for (key, replacement) in [
            ("offset", json!(1)),
            ("nextOffset", json!(2)),
            ("nextOffset", json!(5)),
            ("nextOffset", json!(null)),
            ("items", json!([])),
            ("items", json!([{}])),
            ("total", json!(3)),
        ] {
            let mut invalid = valid.clone();
            invalid[key] = replacement;
            assert!(!valid_page(&request, &invalid), "{invalid}");
        }
        assert!(valid_page(
            &json!({"offset":4,"limit":2}),
            &json!({"offset":4,"nextOffset":null,"total":5,"items":[{}]})
        ));
        assert!(valid_page(
            &json!({"offset":6,"limit":2}),
            &json!({"offset":6,"nextOffset":null,"total":5,"items":[]})
        ));
    }

    #[test]
    fn spreadsheet_write_receipt_must_match_change_status_and_path_count() {
        let saved = json!({"changed":true,"paths":["Template.xml"],"snapshot":"before","resultSnapshot":"after"});
        assert!(valid_edit_receipt(&saved));
        let unchanged =
            json!({"changed":false,"paths":[],"snapshot":"before","resultSnapshot":"before"});
        assert!(valid_edit_receipt(&unchanged));
        for (key, replacement) in [
            ("changed", json!(false)),
            ("resultSnapshot", json!("before")),
            ("paths", json!([])),
            ("paths", json!(["one", "two"])),
        ] {
            let mut invalid = saved.clone();
            invalid[key] = replacement;
            assert!(!valid_edit_receipt(&invalid), "{invalid}");
        }
        let mut invalid = unchanged;
        invalid["resultSnapshot"] = json!("after");
        assert!(!valid_edit_receipt(&invalid));
    }
}
