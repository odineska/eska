//! Shared semantic tool request schemas. Source and cell write gates remain in Rust.
use serde_json::{Value, json};
fn snapshot() -> Value {
    json!({"type":"string","pattern":"^[a-f0-9]{64}$"})
}
fn address(text: bool) -> Value {
    let mut properties = json!({"row":{"type":"integer","minimum":0,"maximum":99999},
        "column":{"type":"integer","minimum":0,"maximum":4095}});
    let mut required = vec!["row", "column"];
    if text {
        properties["language"] = json!({"type":"string","pattern":"^[A-Za-z0-9_-]{2,32}$"});
        required.push("language");
    }
    json!({"type":"object","properties":properties,"required":required,"additionalProperties":false})
}
#[must_use]
pub fn spreadsheet_read_schema() -> Value {
    let row = json!({"type":"integer","minimum":0,"maximum":99999});
    let col = json!({"type":"integer","minimum":0,"maximum":4095});
    json!({"type":"object","additionalProperties":false,"required":["schemaVersion","objectId","view"],
      "properties":{
        "schemaVersion":{"const":1},"objectId":{"type":"string","minLength":1},
        "view":{"enum":["overview","areas","parameters","cells","drawings","columns","rows","merges","formats","fonts","lines","pictures","references","diagnostics"]},"snapshot":snapshot(),
        "offset":{"type":"integer","minimum":0,"maximum":250_000,"default":0},
        "limit":{"type":"integer","minimum":1,"maximum":100,"default":64},
        "query":{"type":"string","minLength":1,"maxLength":256},
        "range":{"type":"object","additionalProperties":false,"required":["startRow","endRow","startColumn","endColumn"],
           "properties":{"startRow":row,"endRow":row,"startColumn":col,"endColumn":col}}
      },
      "allOf":[
        {"if":{"properties":{"view":{"const":"overview"}}},"then":{"not":{"anyOf":[{"required":["offset"]},{"required":["limit"]},{"required":["query"]},{"required":["range"]}]}}},
        {"if":{"properties":{"view":{"enum":["areas","drawings"]}}},"then":{"not":{"required":["range"]}}},
        {"if":{"properties":{"view":{"const":"references"}}},"then":{"required":["query"],"not":{"required":["range"]},"properties":{"query":{"pattern":"^(area|parameter|detail|drawing):.+"}}}},
        {"if":{"properties":{"view":{"enum":["columns","rows","merges","formats","fonts","lines","pictures","diagnostics"]}}},"then":{"not":{"anyOf":[{"required":["range"]},{"required":["query"]}]}}},
        {"if":{"required":["offset"],"properties":{"offset":{"minimum":1}}},"then":{"required":["snapshot"]}}
      ]
    })
}
pub(super) fn reference_item_schema() -> Value {
    json!({"type":"object","required":["relativePath","sourceSnapshot","line","column","endColumn","confidence","syntax"],"properties":{
        "relativePath":{"type":"string"},"sourceSnapshot":snapshot(),"line":{"type":"integer","minimum":0},
        "column":{"type":"integer","minimum":0},"endColumn":{"type":"integer","minimum":0},
        "confidence":{"enum":["explicitTemplate","candidate"]},"syntax":{"type":"string"}}})
}
pub(super) fn diagnostic_item_schema() -> Value {
    json!({"type":"object","required":["code","severity","location","subject"],"properties":{
        "code":{"type":"string"},"severity":{"enum":["error","warning"]},
        "location":{"oneOf":[{"type":"null"},{"type":"object","required":["row","column","columnsId"],"properties":{"row":{"type":"integer","minimum":0},"column":{"type":"integer","minimum":0},"columnsId":{"type":["string","null"]}}}]},
        "subject":{"type":"object"}}})
}
fn format_patch_schema() -> Value {
    json!({"type":"object","additionalProperties":false,"minProperties":1,
        "properties":{"backColor":{"type":"string","pattern":"^#[0-9A-Fa-f]{6}$"},
        "textColor":{"type":"string","pattern":"^#[0-9A-Fa-f]{6}$"},
        "horizontalAlignment":{"enum":["Left","Center","Right"]}}})
}

fn insert_branch(apply: bool) -> Value {
    let content = json!({"oneOf":[
       {"type":"object","additionalProperties":false,"required":["kind","text"],"properties":{"kind":{"enum":["text","template"]},"text":{"type":"string","maxLength":16384}}},
       {"type":"object","additionalProperties":false,"required":["kind","name"],"properties":{"kind":{"const":"parameter"},"name":{"type":"string","minLength":1,"maxLength":128},"detailParameter":{"type":"string","minLength":1,"maxLength":128}}},
       {"type":"object","additionalProperties":false,"required":["kind"],"properties":{"kind":{"const":"styleOnly"}}}
    ]});
    let mut cell = address(false);
    cell["properties"]["formatIndex"] = json!({"type":"integer","minimum":0,"maximum":50_000,"description":"0 represents an explicitly unformatted blank cell (styleOnly only)."});
    cell["properties"]["patch"] = format_patch_schema();
    cell["properties"]["content"] = content;
    cell["required"]
        .as_array_mut()
        .expect("address required")
        .push(json!("content"));
    cell["not"] = json!({"required":["formatIndex","patch"]});
    let mut properties = json!({"schemaVersion":{"const":1},"objectId":{"type":"string","minLength":1},
        "snapshot":snapshot(),"operation":{"const":"insertCells"},"cells":{"type":"array","minItems":1,"maxItems":512,"items":cell}});
    let mut required = vec![
        "schemaVersion",
        "objectId",
        "snapshot",
        "operation",
        "cells",
    ];
    if apply {
        properties["outputSnapshot"] = snapshot();
        required.push("outputSnapshot");
    }
    json!({"type":"object","additionalProperties":false,"required":required,"properties":properties})
}

fn edit_branch(text: bool, apply: bool) -> Value {
    let mut properties = json!({"schemaVersion":{"const":1},"objectId":{"type":"string","minLength":1},
        "snapshot":snapshot(),"operation":{"const": if text {"text"} else {"format"}},"cell":address(text)});
    let mut required = vec!["schemaVersion", "objectId", "snapshot", "operation", "cell"];
    if text {
        properties["text"] = json!({"type":"string","maxLength":16384});
        required.push("text");
    } else {
        properties["patch"] = format_patch_schema();
        required.push("patch");
    }
    if apply {
        properties["outputSnapshot"] = snapshot();
        required.push("outputSnapshot");
    }
    json!({"type":"object","properties":properties,"required":required,"additionalProperties":false})
}

fn edit_branches(apply: bool, format_writable: bool) -> Vec<Value> {
    let mut branches = vec![edit_branch(true, apply)];
    if format_writable {
        branches.push(edit_branch(false, apply));
    }
    branches
}

#[must_use]
pub fn spreadsheet_edit_schema(apply: bool, format_writable: bool) -> Value {
    json!({"oneOf":edit_branches(apply,format_writable)})
}

/// Public authoring operation schemas discovered from the exact source profile.
#[must_use]
pub fn spreadsheet_authoring_schema(
    apply: bool,
    format_writable: bool,
    insert_writable: bool,
) -> Value {
    let mut branches = edit_branches(apply, format_writable);
    if insert_writable {
        branches.push(insert_branch(apply));
    }
    json!({"oneOf":branches})
}

fn style_key() -> Value {
    json!({"type":"string","pattern":"^[A-Za-z0-9_-]{1,64}$"})
}
fn style_ref() -> Value {
    json!({"oneOf":[
        {"type":"object","additionalProperties":false,"required":["existing"],"properties":{"existing":{"type":"integer","minimum":0,"maximum":20_000}}},
        {"type":"object","additionalProperties":false,"required":["key"],"properties":{"key":style_key()}}
    ]})
}
fn named_styles(spec: &Value, max: usize) -> Value {
    json!({"type":"array","maxItems":max,"items":{"type":"object","additionalProperties":false,"required":["key","spec"],"properties":{"key":style_key(),"spec":spec}}})
}
fn style_book_schema() -> Value {
    let font = json!({"type":"object","additionalProperties":false,"required":["name","height","decorations","kind","scale"],"properties":{
        "name":{"type":"string","minLength":1,"maxLength":128},"height":{"type":"number","minimum":1,"maximum":200},
        "decorations":{"type":"array","uniqueItems":true,"items":{"enum":["bold","italic","underline","strikeout"]}},"kind":{"const":"Absolute"},"scale":{"const":100}}});
    let line = json!({"type":"object","additionalProperties":false,"required":["kind","width","gap","style"],"properties":{
        "kind":{"enum":["cell","drawing"]},"width":{"type":"integer","minimum":0,"maximum":20},"gap":{"const":false},"style":{"enum":["None","Solid","Dotted"]}}});
    let rgb = json!({"type":"string","pattern":"^#[0-9a-fA-F]{6}$"});
    let mut format = json!({"type":"object","additionalProperties":false,"properties":{
        "width":{"type":"integer","minimum":0,"maximum":100_000},"height":{"type":"integer","minimum":0,"maximum":100_000},
        "backColor":{"anyOf":[rgb,{"const":"style:FieldBackColor"}]},"textColor":rgb,"borderColor":rgb,
        "horizontalAlignment":{"enum":["Left","Center","Right"]},"verticalAlignment":{"enum":["Top","Center","Bottom"]},
        "textPlacement":{"enum":["Wrap","Cut"]},"fillType":{"enum":["Text","Parameter","Template"]},
        "numberFormat":{"type":"object","additionalProperties":false,"properties":{"ru":{"type":"string","maxLength":4096}}},
        "pattern":{"const":"WithoutPattern"},"indent":{"type":"integer","minimum":0,"maximum":1000}}});
    for field in [
        "font",
        "border",
        "leftBorder",
        "rightBorder",
        "topBorder",
        "bottomBorder",
        "drawingBorder",
    ] {
        format["properties"][field] = json!({"$ref":"#/$defs/styleRef"});
    }
    for field in [
        "hyperLink",
        "hidden",
        "drawingHaveLeftBorder",
        "drawingHaveTopBorder",
        "drawingHaveRightBorder",
        "drawingHaveBottomBorder",
    ] {
        format["properties"][field] = json!({"type":"boolean"});
    }
    json!({"type":"object","additionalProperties":false,"required":["fonts","lines","formats"],"properties":{
        "fonts":named_styles(&font,64),"lines":named_styles(&line,64),"formats":named_styles(&format,128)
    }})
}
fn define_styles_branch(apply: bool) -> Value {
    let mut properties = json!({"schemaVersion":{"const":1},"objectId":{"type":"string","minLength":1},"snapshot":snapshot(),
        "operation":{"const":"defineStyles"},"styles":style_book_schema()});
    let mut required = vec![
        "schemaVersion",
        "objectId",
        "snapshot",
        "operation",
        "styles",
    ];
    if apply {
        properties["outputSnapshot"] = snapshot();
        required.push("outputSnapshot");
    }
    json!({"type":"object","additionalProperties":false,"required":required,"properties":properties})
}

fn geometry_scope(create: &str) -> Value {
    let mut named =
        json!({"type":"object","additionalProperties":false,"required":[create],"properties":{}});
    named["properties"][create] = style_key();
    json!({"oneOf":[{"const":"main"},{"type":"object","additionalProperties":false,"required":["existing"],"properties":{"existing":{"type":"string","pattern":"^[0-9a-fA-F-]{36}$"}}},named]})
}
fn geometry_branch(apply: bool) -> Value {
    let fmt = json!({"type":"integer","minimum":0,"maximum":50_000});
    let geometry = json!({"type":"object","additionalProperties":false,"required":["columnSets","rows"],"properties":{
        "defaultFormat":{"type":"integer","minimum":1,"maximum":50_000},
        "columnSets":{"type":"array","maxItems":32,"items":{"type":"object","additionalProperties":false,"required":["target","columns"],"properties":{
          "target":geometry_scope("create"),"size":{"type":"integer","minimum":1,"maximum":4096},
          "columns":{"type":"array","maxItems":4096,"items":{"type":"object","additionalProperties":false,"required":["index","formatIndex"],"properties":{
            "index":{"type":"integer","minimum":-1,"maximum":4095},"formatIndex":fmt}}}}}},
        "rows":{"type":"array","maxItems":512,"items":{"type":"object","additionalProperties":false,"required":["row"],"properties":{
          "row":{"type":"integer","minimum":0,"maximum":99_999},"formatIndex":fmt,"scope":geometry_scope("key")}}}
    }});
    let mut properties = json!({"schemaVersion":{"const":1},"objectId":{"type":"string","minLength":1},"snapshot":snapshot(),"operation":{"const":"configureGeometry"},"geometry":geometry});
    let mut required = vec![
        "schemaVersion",
        "objectId",
        "snapshot",
        "operation",
        "geometry",
    ];
    if apply {
        properties["outputSnapshot"] = snapshot();
        required.push("outputSnapshot");
    }
    json!({"type":"object","additionalProperties":false,"required":required,"properties":properties})
}

fn regions_branch(apply: bool) -> Value {
    let row = json!({"type":"integer","minimum":0,"maximum":99_999});
    let col = json!({"type":"integer","minimum":0,"maximum":4095});
    let rect = json!({"type":"object","additionalProperties":false,"required":["row","column","endRow","endColumn"],"properties":{"row":row,"column":col,"endRow":row,"endColumn":col}});
    let area = json!({"type":"object","additionalProperties":false,"required":["name","kind","beginRow","endRow","beginColumn","endColumn"],"properties":{
       "name":{"type":"string","minLength":1,"maxLength":128},"kind":{"enum":["Rows","Columns","Rectangle"]},
       "beginRow":{"type":"integer","minimum":-1,"maximum":99_999},"endRow":{"type":"integer","minimum":-1,"maximum":99_999},
       "beginColumn":{"type":"integer","minimum":-1,"maximum":4095},"endColumn":{"type":"integer","minimum":-1,"maximum":4095},"columnsId":{"type":["string","null"]}}});
    let mut props = json!({"schemaVersion":{"const":1},"objectId":{"type":"string","minLength":1},"snapshot":snapshot(),"operation":{"const":"editRegions"},"regions":{
        "type":"object","additionalProperties":false,"required":["areas","merges","removeAreas","unmerge"],"properties":{
        "areas":{"type":"array","maxItems":512,"items":area},"merges":{"type":"array","maxItems":512,"items":rect},"removeAreas":{"type":"array","maxItems":512,"items":{"type":"string","minLength":1,"maxLength":128}},"unmerge":{"type":"array","maxItems":512,"items":rect}}}});
    let mut required = vec![
        "schemaVersion",
        "objectId",
        "snapshot",
        "operation",
        "regions",
    ];
    if apply {
        props["outputSnapshot"] = snapshot();
        required.push("outputSnapshot");
    }
    json!({"type":"object","additionalProperties":false,"required":required,"properties":props})
}

fn drawings_branch(apply: bool) -> Value {
    let row = json!({"type":"integer","minimum":0,"maximum":99_999});
    let col = json!({"type":"integer","minimum":0,"maximum":4095});
    let offset = json!({"type":"integer","minimum":-1_000_000,"maximum":1_000_000});
    let picture = json!({"type":"object","additionalProperties":false,"required":["key","spec"],"properties":{"key":style_key(),"spec":{"oneOf":[{"type":"object","required":["kind"],"additionalProperties":false,"properties":{"kind":{"const":"empty"}}},{"type":"object","additionalProperties":false,"required":["kind","base64"],"properties":{"kind":{"const":"png"},"base64":{"type":"string","maxLength":699_060}}}]}}});
    let drawing = json!({"type":"object","additionalProperties":false,"required":["key","kind","formatIndex","beginRow","beginRowOffset","endRow","endRowOffset","beginColumn","beginColumnOffset","endColumn","endColumnOffset","autoSize","pictureSize","names"],"properties":{
      "key":style_key(),"kind":{"enum":["Picture","Text"]},"formatIndex":{"type":"integer","minimum":1,"maximum":50_000},
      "beginRow":row,"endRow":row,"beginColumn":col,"endColumn":col,"beginRowOffset":offset,"endRowOffset":offset,"beginColumnOffset":offset,"endColumnOffset":offset,
      "columnsId":{"type":"string"},"autoSize":{"const":false},"pictureSize":{"enum":["Proportionally","Stretch"]},"zOrder":{"type":"integer","minimum":1},"picture":style_ref(),
      "parameter":{"type":"string","minLength":1,"maxLength":128},"detailParameter":{"type":"string","minLength":1,"maxLength":4096},"names":{"type":"array","maxItems":8,"items":{"type":"string","minLength":1,"maxLength":128}}}});
    let mut props = json!({"schemaVersion":{"const":1},"objectId":{"type":"string","minLength":1},"snapshot":snapshot(),"operation":{"const":"defineDrawings"},"drawings":{"type":"object","additionalProperties":false,"required":["pictures","drawings"],"properties":{"pictures":{"type":"array","maxItems":32,"items":picture},"drawings":{"type":"array","maxItems":128,"items":drawing}}}});
    let mut required = vec![
        "schemaVersion",
        "objectId",
        "snapshot",
        "operation",
        "drawings",
    ];
    if apply {
        props["outputSnapshot"] = snapshot();
        required.push("outputSnapshot");
    }
    json!({"type":"object","additionalProperties":false,"required":required,"properties":props})
}

fn copy_range_branch(apply: bool) -> Value {
    let row = json!({"type":"integer","minimum":0,"maximum":99999});
    let col = json!({"type":"integer","minimum":0,"maximum":4095});
    let mut props = json!({"schemaVersion":{"const":1},"objectId":{"type":"string","minLength":1},"snapshot":snapshot(),"operation":{"const":"copyRange"},"copy":{"type":"object","additionalProperties":false,"required":["source","destination"],"properties":{"source":{"type":"object","additionalProperties":false,"required":["row","column","endRow","endColumn"],"properties":{"row":row,"column":col,"endRow":row,"endColumn":col}},"destination":{"type":"object","additionalProperties":false,"required":["row","column"],"properties":{"row":row,"column":col}}}}});
    let mut required = vec!["schemaVersion", "objectId", "snapshot", "operation", "copy"];
    if apply {
        props["outputSnapshot"] = snapshot();
        required.push("outputSnapshot");
    }
    json!({"type":"object","additionalProperties":false,"required":required,"properties":props})
}

fn rename_layout_branch(apply: bool) -> Value {
    let name = json!({"type":"string","minLength":1,"maxLength":128});
    let mut properties = json!({"schemaVersion":{"const":1},"objectId":{"type":"string","minLength":1},"snapshot":snapshot(),"operation":{"const":"renameLayout"},"rename":{"type":"object","additionalProperties":false,"required":["kind","from","to","acknowledgeCodeUnchanged"],"properties":{"kind":{"enum":["area","parameter","detail"]},"from":name,"to":name,"acknowledgeCodeUnchanged":{"const":true}}}});
    let mut required = vec![
        "schemaVersion",
        "objectId",
        "snapshot",
        "operation",
        "rename",
    ];
    if apply {
        properties["outputSnapshot"] = snapshot();
        required.push("outputSnapshot");
    }
    json!({"type":"object","additionalProperties":false,"required":required,"properties":properties})
}

fn paint_format_branch(apply: bool) -> Value {
    let row = json!({"type":"integer","minimum":0,"maximum":99999});
    let col = json!({"type":"integer","minimum":0,"maximum":4095});
    let mut properties = json!({"schemaVersion":{"const":1},"objectId":{"type":"string","minLength":1},"snapshot":snapshot(),"operation":{"const":"paintFormat"},"paint":{"type":"object","additionalProperties":false,"required":["sourceRow","sourceColumn","range"],"properties":{
      "sourceRow":row,"sourceColumn":col,"range":{"type":"object","additionalProperties":false,"required":["row","column","endRow","endColumn"],"properties":{"row":row,"column":col,"endRow":row,"endColumn":col}}}}});
    let mut required = vec![
        "schemaVersion",
        "objectId",
        "snapshot",
        "operation",
        "paint",
    ];
    if apply {
        properties["outputSnapshot"] = snapshot();
        required.push("outputSnapshot");
    }
    json!({"type":"object","additionalProperties":false,"required":required,"properties":properties})
}

fn replace_text_branch(apply: bool) -> Value {
    let mut properties = json!({"schemaVersion":{"const":1},"objectId":{"type":"string","minLength":1},"snapshot":snapshot(),"operation":{"const":"replaceText"},"replace":{"type":"object","additionalProperties":false,"required":["query","replacement","language","caseSensitive"],"properties":{
        "query":{"type":"string","minLength":1,"maxLength":1024},"replacement":{"type":"string","maxLength":16384},"language":{"type":"string"},"caseSensitive":{"type":"boolean"},"wholeCell":{"type":"boolean"},
        "range":{"type":"object","additionalProperties":false,"required":["row","column","endRow","endColumn"],"properties":{"row":{"type":"integer","minimum":0,"maximum":99999},"column":{"type":"integer","minimum":0,"maximum":4095},"endRow":{"type":"integer","minimum":0,"maximum":99999},"endColumn":{"type":"integer","minimum":0,"maximum":4095}}}
    }}});
    let mut required = vec![
        "schemaVersion",
        "objectId",
        "snapshot",
        "operation",
        "replace",
    ];
    if apply {
        properties["outputSnapshot"] = snapshot();
        required.push("outputSnapshot");
    }
    json!({"type":"object","additionalProperties":false,"required":required,"properties":properties})
}

/// Exact per-source request schemas include fully typed style records.
#[must_use]
#[allow(clippy::fn_params_excessive_bools)] // Independent wire capability flags.
pub fn spreadsheet_full_schema(
    apply: bool,
    format_writable: bool,
    insert_writable: bool,
    style_writable: bool,
    geometry_writable: bool,
    regions_writable: bool,
    drawings_writable: bool,
) -> Value {
    let mut branches = edit_branches(apply, format_writable);
    if insert_writable {
        branches.push(insert_branch(apply));
    }
    if insert_writable && regions_writable {
        branches.push(copy_range_branch(apply));
    }
    if style_writable {
        branches.push(define_styles_branch(apply));
    }
    if geometry_writable {
        branches.push(geometry_branch(apply));
    }
    if regions_writable {
        branches.push(regions_branch(apply));
    }
    if drawings_writable {
        branches.push(drawings_branch(apply));
    }
    if format_writable {
        branches.push(replace_text_branch(apply));
        branches.push(paint_format_branch(apply));
        branches.push(rename_layout_branch(apply));
    }
    let mut schema = json!({"oneOf":branches});
    if style_writable {
        schema["$defs"] = json!({"styleRef":style_ref()});
    }
    schema
}

/// The static tools catalogue is deliberately compact. The exact live request
/// schema, including nested styles and capabilities, is in the overview.
#[must_use]
pub fn spreadsheet_static_schema(apply: bool) -> Value {
    let mut properties = json!({"schemaVersion":{"const":1},"objectId":{"type":"string","minLength":1},
        "snapshot":snapshot(),"operation":{},
        "cell":{"type":"object"},"text":{"type":"string","maxLength":16384},"patch":{"type":"object","minProperties":1},
        "cells":{"type":"array","minItems":1,"maxItems":512},"styles":{"type":"object"},"geometry":{"type":"object"},"regions":{"type":"object"},"drawings":{"type":"object"},"replace":{"type":"object"},"paint":{"type":"object"},"rename":{"type":"object"},"copy":{"type":"object"}});
    let mut required = vec!["schemaVersion", "objectId", "snapshot", "operation"];
    if apply {
        properties["outputSnapshot"] = snapshot();
        required.push("outputSnapshot");
    }
    json!({"type":"object","additionalProperties":false,"required":required,"properties":properties,
    "oneOf":[
        {"properties":{"operation":{"const":"text"}},"required":["cell","text"]},
        {"properties":{"operation":{"const":"format"}},"required":["cell","patch"]},
        {"properties":{"operation":{"const":"insertCells"}},"required":["cells"]},
        {"properties":{"operation":{"const":"defineStyles"}},"required":["styles"]},
        {"properties":{"operation":{"const":"configureGeometry"}},"required":["geometry"]},
        {"properties":{"operation":{"const":"editRegions"}},"required":["regions"]},
        {"properties":{"operation":{"const":"defineDrawings"}},"required":["drawings"]},
        {"properties":{"operation":{"const":"replaceText"}},"required":["replace"]},
        {"properties":{"operation":{"const":"paintFormat"}},"required":["paint"]},
        {"properties":{"operation":{"const":"renameLayout"}},"required":["rename"]},
        {"properties":{"operation":{"const":"copyRange"}},"required":["copy"]}
    ]})
}
