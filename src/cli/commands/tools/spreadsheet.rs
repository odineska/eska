//! Spreadsheet tools expose bounded semantic queries and the same reviewed writes as Explorer.
use serde_json::{Value, json};

pub(super) const COMPARE: &str = "metadata.spreadsheet_compare";
pub(super) const READ: &str = "metadata.spreadsheet_read";
pub(super) const PREVIEW: &str = "metadata.spreadsheet_preview";
pub(super) const APPLY: &str = "metadata.spreadsheet_apply";
pub(super) const CREATE_PREVIEW: &str = "metadata.spreadsheet_create_preview";
pub(super) const CREATE_APPLY: &str = "metadata.spreadsheet_create_apply";

pub(super) fn handles(name: &str) -> bool {
    matches!(
        name,
        READ | COMPARE | PREVIEW | APPLY | CREATE_PREVIEW | CREATE_APPLY
    )
}

use eska_presentation::arguments::project::metadata::{
    spreadsheet_read_schema, spreadsheet_static_schema,
};
fn snapshot() -> Value {
    json!({"type":"string","pattern":"^[a-f0-9]{64}$"})
}

pub(super) fn describe(name: &str, descriptor: &mut Value) {
    if name == COMPARE {
        describe_comparison(descriptor);
        return;
    }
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
            "oneOf":[
              {"properties":{"operation":{"const":"insertCells"}},"required":["cells","inserted"]},
              {"properties":{"operation":{"const":"defineDrawings"}},"required":["pictureIds","drawingIds","addedPictures","addedDrawings","addedNames"]},
              {"properties":{"operation":{"const":"editRegions"}},"required":["addedAreas","removedAreas","merged","unmerged"]},
              {"properties":{"operation":{"const":"configureGeometry"}},"required":["columnSetIds","changedColumnRecords","changedRows","defaultChanged"]},
              {"properties":{"operation":{"const":"defineStyles"}},"required":["fontIds","lineIds","formatIds","addedFonts","addedLines","addedFormats"]},
              {"properties":{"operation":{"const":"replaceText"}},"required":["cells","matchedCells","occurrences","skippedCells","skippedOccurrences","unchangedCells","unexaminedCells"]},
              {"properties":{"operation":{"const":"paintFormat"}},"required":["sourceFormat","cells","skippedCells","missingCells","unchangedCells","addedFormats"]},
              {"properties":{"operation":{"const":"renameLayout"}},"required":["occurrences","total","codeUnchanged"]},
              {"properties":{"operation":{"const":"copyRange"}},"required":["cells","merges"]},
              {"properties":{"operation":{"enum":["text","format"]}},"required":["cell","before","after"]}],
            "properties":{"objectId":{"type":"string"},"columnSetIds":{"type":"object"},"changedColumnRecords":{"type":"integer"},"changedRows":{"type":"integer"},"defaultChanged":{"type":"boolean"},"fontIds":{"type":"object"},"lineIds":{"type":"object"},"formatIds":{"type":"object"},"cells":{"type":"array"},"inserted":{"type":"integer"},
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

fn describe_comparison(descriptor: &mut Value) {
    descriptor["inputSchema"]["properties"]["request"] = json!({"type":"object","additionalProperties":false,"required":["schemaVersion","beforeObjectId","afterObjectId","view"],"properties":{"schemaVersion":{"const":1},"beforeObjectId":{"type":"string"},"afterObjectId":{"type":"string"},"beforeSnapshot":snapshot(),"afterSnapshot":snapshot(),"view":{"enum":["overview","cells","rows","columnSets","drawings"]},"offset":{"type":"integer","minimum":0,"maximum":200_000},"limit":{"type":"integer","minimum":1,"maximum":100}}});
    descriptor["outputSchema"] = json!({"type":"object","required":["schema_version","result"],"properties":{"schema_version":{"const":1},"result":{"type":"object","required":["beforeObjectId","afterObjectId","beforeSnapshot","afterSnapshot","view","projectionOnly","uncompared","sourceChanged","cellChanges","rowChanges","columnSetChanges","drawingChanges","remappedDrawings","pictureResourcesChanged"],"properties":{"beforeObjectId":{"type":"string"},"afterObjectId":{"type":"string"},"beforeSnapshot":snapshot(),"afterSnapshot":snapshot(),"view":{"enum":["overview","cells","rows","columnSets","drawings"]},"projectionOnly":{"const":true},"uncompared":{"type":"array","items":{"type":"string"}},"sourceChanged":{"type":"boolean"},"cellChanges":{"type":"integer"},"rowChanges":{"type":"integer"},"columnSetChanges":{"type":"integer"},"drawingChanges":{"type":"integer"},"remappedDrawings":{"type":"integer"},"pictureResourcesChanged":{"type":"boolean"},"items":{"type":"array"},"offset":{"type":"integer"},"total":{"type":"integer"},"nextOffset":{"type":["integer","null"]}}}}});
    descriptor["inputSchema"]["properties"]["request"]["dependentRequired"] =
        json!({"beforeSnapshot":["afterSnapshot"],"afterSnapshot":["beforeSnapshot"]});
    descriptor["inputSchema"]["properties"]["request"]["allOf"] = json!([
      {"if":{"properties":{"view":{"const":"overview"}}},"then":{"not":{"anyOf":[{"required":["offset"]},{"required":["limit"]}]}}},
      {"if":{"required":["offset"],"properties":{"offset":{"minimum":1}}},"then":{"required":["beforeSnapshot","afterSnapshot"]}}
    ]);
    descriptor["errorSchema"] = super::workflow::error_schema();
}
fn valid_uncompared(value: &Value) -> bool {
    value.as_array().is_some_and(|fields| {
        let mut fields = fields.iter().filter_map(Value::as_str).peekable();
        if fields.peek() == Some(&"drawings") {
            fields.next();
        }
        if fields.peek() == Some(&"pictureResources") {
            fields.next();
        }
        fields.eq(["effectiveCellFormatting", "unprojectedXml"])
            && value
                .as_array()
                .is_some_and(|v| v.iter().all(Value::is_string))
    })
}
fn valid_comparison(request: &Value, result: &Value) -> bool {
    if result["projectionOnly"] != true
        || !valid_uncompared(&result["uncompared"])
        || result["view"] != request["view"]
        || ["beforeObjectId", "afterObjectId"]
            .into_iter()
            .any(|key| result[key] != request[key])
        || ["beforeSnapshot", "afterSnapshot"]
            .into_iter()
            .any(|key| !digest(&result[key]) || request.get(key).is_some_and(|v| v != &result[key]))
        || ![
            "cellChanges",
            "rowChanges",
            "columnSetChanges",
            "remappedColumnSets",
            "drawingChanges",
            "remappedDrawings",
        ]
        .into_iter()
        .all(|key| result[key].is_u64())
        || ![
            "sourceChanged",
            "dimensionsChanged",
            "documentSettingsChanged",
            "defaultFormatChanged",
            "areasChanged",
            "mergesChanged",
            "pictureResourcesChanged",
        ]
        .into_iter()
        .all(|key| result[key].is_boolean())
    {
        return false;
    }
    if result["sourceChanged"] == false
        && ([
            "cellChanges",
            "rowChanges",
            "columnSetChanges",
            "remappedColumnSets",
            "drawingChanges",
            "remappedDrawings",
        ]
        .into_iter()
        .any(|key| result[key] != 0)
            || [
                "dimensionsChanged",
                "documentSettingsChanged",
                "defaultFormatChanged",
                "areasChanged",
                "mergesChanged",
                "pictureResourcesChanged",
            ]
            .into_iter()
            .any(|key| result[key] != false))
    {
        return false;
    }
    let key = match request["view"].as_str() {
        Some("overview") => return result.get("items").is_none(),
        Some("cells") => "cellChanges",
        Some("rows") => "rowChanges",
        Some("columnSets") => "columnSetChanges",
        Some("drawings") => "drawingChanges",
        _ => return false,
    };
    result["total"] == result[key]
        && valid_page(request, result)
        && valid_comparison_items(key, &result["items"])
}
fn valid_comparison_items(key: &str, items: &Value) -> bool {
    fn index(value: &Value, limit: u64) -> Option<u64> {
        value.as_u64().filter(|&v| v < limit)
    }
    fn kind(value: &Value) -> bool {
        matches!(value.as_str(), Some("added" | "removed" | "changed"))
    }
    fn flags(item: &Value, keys: &[&str]) -> bool {
        keys.iter().all(|key| item[*key].is_boolean())
    }
    let Some(items) = items.as_array() else {
        return false;
    };
    if key == "drawingChanges" {
        return valid_drawing_items(items);
    }
    let mut previous = None;
    let mut scopes = std::collections::BTreeSet::new();
    for item in items {
        match key {
            "cellChanges" | "rowChanges" => {
                let Some(row) = index(&item["row"], 100_000) else {
                    return false;
                };
                let column = if key == "cellChanges" {
                    if !kind(&item["kind"]) || !flags(item, &["contentChanged", "formatChanged"]) {
                        return false;
                    }
                    let Some(column) = index(&item["column"], 4096) else {
                        return false;
                    };
                    column
                } else {
                    if !flags(item, &["formatChanged", "columnSetChanged"]) {
                        return false;
                    }
                    0
                };
                let coordinate = (row, column);
                if previous.is_some_and(|p| p >= coordinate) {
                    return false;
                }
                previous = Some(coordinate);
            }
            "columnSetChanges" => {
                let Some(id) = item.get("id") else {
                    return false;
                };
                if !(id.is_null()
                    || id.as_str().is_some_and(|v| {
                        v.len() == 36 && v.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-')
                    }))
                    || !scopes.insert(id.as_str())
                    || !kind(&item["kind"])
                    || !flags(item, &["sizeChanged", "defaultFormatChanged"])
                {
                    return false;
                }
                let Some(columns) = item["columns"].as_array() else {
                    return false;
                };
                let mut prev = None;
                for column in columns {
                    let Some(column) = index(column, 4096) else {
                        return false;
                    };
                    if prev.is_some_and(|p| p >= column) {
                        return false;
                    }
                    prev = Some(column);
                }
            }
            _ => return false,
        }
    }
    true
}

fn valid_drawing_items(items: &[Value]) -> bool {
    let (mut before_ids, mut after_ids) = (
        std::collections::BTreeSet::new(),
        std::collections::BTreeSet::new(),
    );
    for item in items {
        let (Some(before), Some(after)) = (item.get("beforeId"), item.get("afterId")) else {
            return false;
        };
        let (a, b) = (
            before.as_u64().filter(|&id| u32::try_from(id).is_ok()),
            after.as_u64().filter(|&id| u32::try_from(id).is_ok()),
        );
        if !matches!(
            (item["kind"].as_str(), a, b),
            (Some("added"), None, Some(_))
                | (Some("removed"), Some(_), None)
                | (Some("changed"), Some(_), Some(_))
        ) || a.is_none() && !before.is_null()
            || b.is_none() && !after.is_null()
            || a.is_some_and(|id| !before_ids.insert(id))
            || b.is_some_and(|id| !after_ids.insert(id))
            || ![
                "contentChanged",
                "geometryChanged",
                "formatChanged",
                "orderChanged",
                "resourceChanged",
            ]
            .iter()
            .all(|key| item[*key].is_boolean())
            || ![
                "contentChanged",
                "geometryChanged",
                "formatChanged",
                "orderChanged",
                "resourceChanged",
            ]
            .iter()
            .any(|k| item[*k] == true)
        {
            return false;
        }
    }
    true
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
    if name == COMPARE {
        return valid_comparison(request, result);
    }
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
    match request["operation"].as_str() {
        Some("replaceText") => return valid_replace_response(request, result),
        Some("paintFormat") => return valid_paint_response(request, result),
        Some("renameLayout") => return valid_rename_layout_response(request, result),
        Some("copyRange") => return valid_copy_range_response(request, result),
        Some("defineDrawings") => return valid_drawings_response(request, result),
        Some("editRegions") => return valid_regions_response(request, result),
        Some("configureGeometry") => return valid_geometry_response(request, result),
        Some("defineStyles") => return valid_style_response(request, result),
        _ => {}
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

fn valid_copy_range_response(request: &Value, result: &Value) -> bool {
    let source = &request["copy"]["source"];
    let dest = &request["copy"]["destination"];
    let (Some(sr), Some(sc), Some(er), Some(ec), Some(dr), Some(dc), Some(cells), Some(merges)) = (
        source["row"].as_u64(),
        source["column"].as_u64(),
        source["endRow"].as_u64(),
        source["endColumn"].as_u64(),
        dest["row"].as_u64(),
        dest["column"].as_u64(),
        result["cells"].as_array(),
        result["merges"].as_array(),
    ) else {
        return false;
    };
    if sr > er
        || sc > ec
        || er >= 100_000
        || ec >= 4096
        || dr >= 100_000
        || dc >= 4096
        || (er - sr + 1).saturating_mul(ec - sc + 1) > 512
        || cells.is_empty()
        || cells.len() > 512
        || merges.len() > 256
        || result["changed"] != true
    {
        return false;
    }
    let (tr, tc) = (dr + er - sr, dc + ec - sc);
    if tr >= 100_000 || tc >= 4096 || (sr <= tr && dr <= er && sc <= tc && dc <= ec) {
        return false;
    }
    let mut seen = std::collections::BTreeSet::new();
    for cell in cells {
        let (Some(r), Some(c), Some(y), Some(x)) = (
            cell["sourceRow"].as_u64(),
            cell["sourceColumn"].as_u64(),
            cell["row"].as_u64(),
            cell["column"].as_u64(),
        ) else {
            return false;
        };
        if cell.as_object().is_none_or(|o| o.len() != 4)
            || r < sr
            || r > er
            || c < sc
            || c > ec
            || y != dr + r - sr
            || x != dc + c - sc
            || !seen.insert((r, c))
        {
            return false;
        }
    }
    let mut rects = Vec::new();
    for merge in merges {
        let (Some(r), Some(c), Some(y), Some(x)) = (
            merge["row"].as_u64(),
            merge["column"].as_u64(),
            merge["endRow"].as_u64(),
            merge["endColumn"].as_u64(),
        ) else {
            return false;
        };
        if merge.as_object().is_none_or(|o| o.len() != 4)
            || r < dr
            || c < dc
            || y > tr
            || x > tc
            || r > y
            || c > x
            || (r == y && c == x)
            || rects
                .iter()
                .any(|&(a, b, d, e)| r <= d && a <= y && c <= e && b <= x)
        {
            return false;
        }
        rects.push((r, c, y, x));
    }
    true
}

fn valid_rename_layout_response(request: &Value, result: &Value) -> bool {
    let Some(items) = result["occurrences"].as_array() else {
        return false;
    };
    let Some(kind) = request["rename"]["kind"].as_str() else {
        return false;
    };
    if items.is_empty()
        || items.len() > 512
        || result["codeUnchanged"] != true
        || result["changed"] != true
        || request["rename"]["acknowledgeCodeUnchanged"] != true
    {
        return false;
    }
    let mut seen = std::collections::BTreeSet::new();
    let mut total = 0u64;
    for item in items {
        let (Some(location), Some(count)) = (item["kind"].as_str(), item["count"].as_u64()) else {
            return false;
        };
        if count == 0 || count > 512 {
            return false;
        }
        let key = match (kind, location) {
            ("area", "area") if count == 1 => (0, 0, 0, ""),
            ("parameter" | "detail", "cell") if count == 1 => {
                let (Some(row), Some(col)) = (item["row"].as_u64(), item["column"].as_u64()) else {
                    return false;
                };
                if row >= 100_000 || col >= 4096 {
                    return false;
                }
                (1, row, col, "")
            }
            ("parameter", "template") => {
                let (Some(row), Some(col), Some(lang)) = (
                    item["row"].as_u64(),
                    item["column"].as_u64(),
                    item["language"].as_str(),
                ) else {
                    return false;
                };
                if row >= 100_000 || col >= 4096 || lang.is_empty() || lang.len() > 32 {
                    return false;
                }
                (2, row, col, lang)
            }
            ("parameter", "drawing") if count == 1 => {
                let Some(id) = item["drawingId"].as_u64() else {
                    return false;
                };
                if id > u64::from(u32::MAX) {
                    return false;
                }
                (3, id, 0, "")
            }
            _ => return false,
        };
        if !seen.insert(key) {
            return false;
        }
        total += count;
    }
    total <= 512 && result["total"] == total
}

fn valid_paint_response(request: &Value, result: &Value) -> bool {
    let range = &request["paint"]["range"];
    let (
        Some(row),
        Some(col),
        Some(er),
        Some(ec),
        Some(cells),
        Some(source),
        Some(skipped),
        Some(missing),
        Some(same),
        Some(added),
    ) = (
        range["row"].as_u64(),
        range["column"].as_u64(),
        range["endRow"].as_u64(),
        range["endColumn"].as_u64(),
        result["cells"].as_array(),
        result["sourceFormat"].as_u64(),
        result["skippedCells"].as_u64(),
        result["missingCells"].as_u64(),
        result["unchangedCells"].as_u64(),
        result["addedFormats"].as_u64(),
    )
    else {
        return false;
    };
    if row > er
        || col > ec
        || er >= 100_000
        || ec >= 4096
        || cells.len() > 512
        || !(1..=50_000).contains(&source)
        || added > cells.len() as u64
        || result["changed"] != (!cells.is_empty())
    {
        return false;
    }
    let count = (er - row + 1) * (ec - col + 1);
    if count > 512
        || skipped
            .checked_add(missing)
            .and_then(|v| v.checked_add(same))
            .and_then(|v| v.checked_add(cells.len() as u64))
            != Some(count)
    {
        return false;
    }
    let mut previous = None;
    cells.iter().all(|c| {
        let (Some(r), Some(k), Some(before), Some(after)) = (
            c["row"].as_u64(),
            c["column"].as_u64(),
            c["beforeFormat"].as_u64(),
            c["afterFormat"].as_u64(),
        ) else {
            return false;
        };
        let valid = (row..=er).contains(&r)
            && (col..=ec).contains(&k)
            && (1..=50_000).contains(&before)
            && (1..=50_000).contains(&after)
            && before != after
            && previous.is_none_or(|p| p < (r, k));
        previous = Some((r, k));
        valid
    })
}

fn valid_replace_response(request: &Value, result: &Value) -> bool {
    let Some(cells) = result["cells"].as_array() else {
        return false;
    };
    if cells.len() > 512 || result["changed"] != (!cells.is_empty()) {
        return false;
    }
    let (
        Some(matched),
        Some(occurrences),
        Some(skipped),
        Some(skipped_occurrences),
        Some(unchanged),
        Some(_unexamined),
    ) = (
        result["matchedCells"].as_u64(),
        result["occurrences"].as_u64(),
        result["skippedCells"].as_u64(),
        result["skippedOccurrences"].as_u64(),
        result["unchangedCells"].as_u64(),
        result["unexaminedCells"].as_u64(),
    )
    else {
        return false;
    };
    if skipped
        .checked_add(unchanged)
        .and_then(|v| v.checked_add(cells.len() as u64))
        != Some(matched)
        || skipped_occurrences < skipped
    {
        return false;
    }
    let range = &request["replace"]["range"];
    let (mut previous, mut total, mut bytes) = (None, 0u64, 0usize);
    for cell in cells {
        let (Some(row), Some(column), Some(before), Some(after), Some(count)) = (
            cell["row"].as_u64(),
            cell["column"].as_u64(),
            cell["before"].as_str(),
            cell["after"].as_str(),
            cell["occurrences"].as_u64(),
        ) else {
            return false;
        };
        if row >= 100_000
            || column >= 4096
            || before == after
            || before.len() > 16 * 1024
            || after.len() > 16 * 1024
            || count == 0
            || previous.is_some_and(|p| p >= (row, column))
            || range.is_object()
                && !(range["row"].as_u64().is_some_and(|v| v <= row)
                    && range["endRow"].as_u64().is_some_and(|v| v >= row)
                    && range["column"].as_u64().is_some_and(|v| v <= column)
                    && range["endColumn"].as_u64().is_some_and(|v| v >= column))
        {
            return false;
        }
        previous = Some((row, column));
        let Some(next) = total.checked_add(count) else {
            return false;
        };
        total = next;
        bytes += before.len() + after.len();
    }
    bytes <= 256 * 1024
        && total
            .checked_add(skipped_occurrences)
            .and_then(|v| v.checked_add(unchanged))
            .is_some_and(|v| v <= occurrences)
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
    #[test]
    fn comparison_pages_reject_malformed_coordinates_and_reference_ids() {
        let cell = json!({"row":2,"column":3,"kind":"changed","contentChanged":true,"formatChanged":false});
        assert!(valid_comparison_items("cellChanges", &json!([cell])));
        assert!(!valid_comparison_items("cellChanges", &json!([cell, cell])));
        let mut invalid = cell;
        invalid["column"] = json!(4096);
        assert!(!valid_comparison_items("cellChanges", &json!([invalid])));
        assert!(!valid_comparison_items(
            "rowChanges",
            &json!([{"row":100_000,"formatChanged":true,"columnSetChanged":false}])
        ));
        assert!(!valid_comparison_items(
            "columnSetChanges",
            &json!([{"kind":"changed","sizeChanged":false,"defaultFormatChanged":true,"columns":[]}])
        ));
        assert!(!valid_comparison_items(
            "columnSetChanges",
            &json!([{"id":null,"kind":"changed","sizeChanged":false,"defaultFormatChanged":true,"columns":[5,5]}])
        ));
    }
}
