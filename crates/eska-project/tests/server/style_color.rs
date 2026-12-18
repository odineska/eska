use super::*;

fn copy_tree(input: &Path, output: &Path) {
    fs::create_dir_all(output).unwrap();
    for entry in fs::read_dir(input).unwrap().map(Result::unwrap) {
        let from = entry.path();
        let to = output.join(entry.file_name());
        if from.is_dir() {
            copy_tree(&from, &to);
        } else {
            fs::copy(from, to).unwrap();
        }
    }
}

fn style_stand() -> support::TestDir {
    let stand = support::TestDir::new();
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/forms/native-style-composition/first");
    copy_tree(&fixture, &stand.0.join("src"));
    fs::write(stand.0.join("eska.toml"), "[project]\ntype='extension'\n").unwrap();
    stand
}

#[test]
fn existing_own_style_color_has_a_reviewed_rpc_edit() {
    let stand = style_stand();
    let body = stand.0.join("src/Styles/F_ReportStyle/Ext/Style.xml");
    let item = stand.0.join("src/StyleItems/F_ProbeColor.xml");
    let original = fs::read_to_string(&body).unwrap();
    let item_source = fs::read_to_string(&item).unwrap();
    for (minor, writable) in [
        (114, true),
        (115, false),
        (115, true),
        (116, false),
        (116, true),
    ] {
        fs::write(&body, &original).unwrap();
        let mut client = Client::new(&stand.0, "ru");
        let hello = client.request("initialize", &json!({
            "apiVersion":{"major":1,"minor":minor},"client":{"name":"style","version":"1"},"allowPropertyEdits":writable
        }));
        assert_eq!(
            hello["capabilities"]["styleColorOverride"] == true,
            minor >= 115 && writable
        );
        assert_eq!(
            hello["capabilities"]["styleColorOverrides"] == true,
            minor >= 116
        );
        let session = client.request("workspace/open", &json!({
            "start":{"value":stand.0,"encoding":"utf-8"},"selection":{"kind":"current"},"diskCache":false
        }));
        let project = &session["projects"][0];
        let mut args = json!({"sessionId":session["sessionId"],"projectId":project["projectId"],"generation":project["generation"],
            "styleId":"style:F_ReportStyle","itemId":"style-item:F_ProbeColor"});
        check_style_rows(&mut client, &args, &body, &original, minor, writable);
        if minor == 114 {
            let result = client.response("metadata/styleColorOverride", &args);
            assert_eq!(result["error"]["code"], -32601);
            client.finish();
            continue;
        }
        let read = client.request("metadata/styleColorOverride", &args);
        assert_eq!(read["writable"], writable);
        assert_eq!(read["value"], "#FF00FF");
        assert_eq!(read["paths"].as_array().unwrap().len(), 4);
        args["snapshot"] = read["snapshot"].clone();
        args["value"] = "#CC22EE".into();
        if !writable {
            assert_eq!(
                client.response("metadata/styleColorOverridePreview", &args)["error"]["data"]["kind"],
                "property_read_only"
            );
            client.finish();
            continue;
        }
        let preview = client.request("metadata/styleColorOverridePreview", &args);
        assert_eq!(preview["before"], "#FF00FF");
        assert_eq!(preview["after"], "#CC22EE");
        assert_eq!(fs::read_to_string(&body).unwrap(), original);
        args["outputSnapshot"] = preview["outputSnapshot"].clone();
        fs::write(&item, format!("{item_source}<!-- stale snapshot -->")).unwrap();
        assert!(client.response("metadata/styleColorOverrideApply", &args)["error"].is_object());
        assert_eq!(fs::read_to_string(&body).unwrap(), original);
        fs::write(&item, &item_source).unwrap();
        let applied = client.request("metadata/styleColorOverrideApply", &args);
        assert_eq!(applied["changed"], true);
        assert_eq!(
            fs::read_to_string(&body).unwrap(),
            original.replace("#FF00FF", "#CC22EE")
        );
        client.finish();
    }
}

fn check_style_rows(
    client: &mut Client,
    args: &Value,
    body: &Path,
    original: &str,
    minor: u32,
    writable: bool,
) {
    let mut listing_args = args.clone();
    listing_args.as_object_mut().unwrap().remove("itemId");
    let listing = client.response("metadata/styleColorOverrides", &listing_args);
    if minor < 116 {
        assert_eq!(listing["error"]["code"], -32601);
    } else {
        assert_eq!(
            listing["result"]["items"],
            json!([
                {"name":"ActivityColor","kind":"color","itemId":null,"value":"#228800","writable":false},
                {"name":"StyleItem.ProbeColor","kind":"color","itemId":null,"value":"#00FF00","writable":false},
                {"name":"StyleItem.ProbeFont","kind":"color","itemId":null,"value":"#000000","writable":false},
                {"name":"StyleItem.F_ProbeColor","kind":"color","itemId":"style-item:F_ProbeColor","value":"#FF00FF","writable":writable},
                {"name":"StyleItem.F_ProbeFont","kind":"font","itemId":null,"value":null,"writable":false}
            ])
        );
        assert_eq!(listing["result"]["generation"], args["generation"]);
        fs::write(
            body,
            original.replace(
                "</Style>",
                "<Item name=\"StyleItem.F_ProbeColor\"><Color>#0A2B3C</Color></Item></Style>",
            ),
        )
        .unwrap();
        let duplicate = client.request("metadata/styleColorOverrides", &listing_args);
        let rows = duplicate["items"].as_array().unwrap();
        assert_eq!(rows.len(), 5);
        assert!(
            rows.iter()
                .any(|row| row["name"] == "ActivityColor" && row["value"] == "#228800")
        );
        assert_eq!(
            rows[3],
            json!({
                "name":"StyleItem.F_ProbeColor","kind":"other","itemId":null,"value":null,"writable":false
            })
        );
        fs::write(body, original).unwrap();
        listing_args["styleId"] = "style:ProbeStyleValues".into();
        let borrowed = client.request("metadata/styleColorOverrides", &listing_args);
        assert_eq!(borrowed["items"], json!([]));
    }
}

#[test]
fn own_font_height_is_a_reviewed_scalar_with_exact_undo() {
    let stand = style_stand();
    let source = stand.0.join("src/StyleItems/F_ProbeFont.xml");
    let payload = stand.0.join("src/Styles/F_ReportStyle/Ext/Style.xml");
    let original = fs::read_to_string(&source).unwrap();
    let unchanged = fs::read(&payload).unwrap();
    for writable in [false, true] {
        let mut client = Client::new(&stand.0, "ru");
        let hello = client.request("initialize", &json!({
            "apiVersion":{"major":1,"minor":116},"client":{"name":"style","version":"1"},"allowPropertyEdits":writable
        }));
        assert_eq!(hello["capabilities"]["propertyEditing"], writable);
        let session = client.request("workspace/open", &json!({
            "start":{"value":stand.0,"encoding":"utf-8"},"selection":{"kind":"current"},"diskCache":false
        }));
        let project = &session["projects"][0];
        let mut args = json!({"sessionId":session["sessionId"],"projectId":project["projectId"],"generation":project["generation"],
            "objectId":"style-item:F_ProbeFont"});
        let read = client.request("metadata/propertyEditing", &args);
        let schema = |document: &Value| {
            document["fields"]
                .as_array()
                .unwrap()
                .iter()
                .find(|field| field["schema"]["domain"] == "styleFontHeight")
                .cloned()
        };
        let height = schema(&read).unwrap();
        assert_eq!(height["value"], "16");
        assert_eq!(height["schema"]["kind"], "text");
        assert_eq!(read["writable"], true);
        args["objectId"] = "style-item:ProbeFont".into();
        let adopted = client.request("metadata/propertyEditing", &args);
        assert!(schema(&adopted).is_none());
        args["objectId"] = "style-item:F_ProbeFont".into();
        args["snapshot"] = read["snapshot"].clone();
        args["path"] = height["path"].clone();
        args["change"] = json!({"kind":"text","value":"18,5"});
        if !writable {
            assert_eq!(
                client.response("metadata/updateProperty", &args)["error"]["data"]["kind"],
                "property_read_only"
            );
            client.finish();
            continue;
        }
        let preview = client.request("metadata/previewProperty", &args);
        assert_eq!(preview["valid"], true);
        assert_eq!(preview["changed"], true);
        assert_eq!(fs::read_to_string(&source).unwrap(), original);
        let mut invalid = args.clone();
        for rejected in ["0", "18.", "18.55", "72.1"] {
            invalid["change"]["value"] = rejected.into();
            assert!(client.response("metadata/updateProperty", &invalid)["error"].is_object());
        }
        assert_eq!(fs::read_to_string(&source).unwrap(), original);
        fs::write(&source, format!("{original}<!-- external edit -->")).unwrap();
        assert!(client.response("metadata/updateProperty", &args)["error"].is_object());
        assert_eq!(
            fs::read_to_string(&source).unwrap(),
            format!("{original}<!-- external edit -->")
        );
        fs::write(&source, &original).unwrap();
        let change = client.request("metadata/updateProperty", &args);
        assert_eq!(schema(&change["editing"]).unwrap()["value"], "18.5");
        assert_eq!(
            fs::read_to_string(&source).unwrap(),
            original.replace("height=\"16\"", "height=\"18.5\"")
        );
        assert_eq!(fs::read(&payload).unwrap(), unchanged);
        let undo = json!({"sessionId":session["sessionId"],"projectId":project["projectId"],"generation":change["generation"],
            "objectId":"style-item:F_ProbeFont","snapshot":change["editing"]["snapshot"],"direction":"undo"});
        let reverted = client.request("metadata/undoProperty", &undo);
        assert_eq!(schema(&reverted["editing"]).unwrap()["value"], "16");
        assert_eq!(fs::read_to_string(&source).unwrap(), original);
        client.finish();
    }
}

#[test]
fn style_rows_expose_only_declared_typed_synonyms_in_both_locales() {
    fn insert(path: &Path, before: &str, value: &str) {
        let xml = fs::read_to_string(path).unwrap();
        assert_eq!(xml.matches(before).count(), 1);
        fs::write(path, xml.replace(before, value)).unwrap();
    }
    let stand = style_stand();
    let src = stand.0.join("src");
    let own = src.join("StyleItems/F_ProbeColor.xml");
    let item = |language, content| {
        format!(
            "<v8:item><v8:lang>{language}</v8:lang><v8:content>{content}</v8:content></v8:item>"
        )
    };
    let localized = |value| format!("<Synonym>{value}</Synonym>");
    insert(
        &own,
        "<Synonym/>",
        &localized(item("ru", "Цвет отчёта") + &item("en", "Report color")),
    );
    insert(
        &src.join("StyleItems/ProbeColor.xml"),
        "<Comment/>",
        &(localized(item("ru", "Исходный цвет")) + "<Comment/>"),
    );
    insert(
        &src.join("StyleItems/F_ProbeFont.xml"),
        "<Synonym/>",
        &localized(item("en", "Report font")),
    );
    insert(
        &src.join("StyleItems/ProbeFont.xml"),
        "<Comment/>",
        "<Synonym><item><lang>ru</lang><content>Неверное пространство имён</content></item></Synonym><Comment/>",
    );
    fs::write(
        src.join("StyleItems/F_Unregistered.xml"),
        fs::read_to_string(own)
            .unwrap()
            .replace("F_ProbeColor", "F_Unregistered"),
    )
    .unwrap();
    insert(
        &src.join("Styles/F_ReportStyle/Ext/Style.xml"),
        "</Style>",
        "<Item name=\"StyleItem.F_Unregistered\"><Color>#112233</Color></Item></Style>",
    );
    let mut previous = None;
    for locale in ["ru", "en"] {
        let mut client = Client::new(&stand.0, locale);
        client.request("initialize", &json!({
            "apiVersion":{"major":1,"minor":116},"client":{"name":"style","version":"1"},"allowPropertyEdits":true
        }));
        let workspace = client.request("workspace/open", &json!({
            "start":{"value":stand.0,"encoding":"utf-8"},"selection":{"kind":"current"},"diskCache":false
        }));
        let project = &workspace["projects"][0];
        let listed = client.request("metadata/styleColorOverrides", &json!({"sessionId":workspace["sessionId"],
            "projectId":project["projectId"],"generation":project["generation"],"styleId":"style:F_ReportStyle"}));
        let items = listed["items"].as_array().unwrap();
        let row = |name| items.iter().find(|row| row["name"] == name).unwrap();
        let own = row("StyleItem.F_ProbeColor");
        assert_eq!(
            own["synonyms"],
            json!([
                {"language":"ru","content":"Цвет отчёта"}, {"language":"en","content":"Report color"}
            ])
        );
        assert_eq!(own["writable"], true);
        let adopted = row("StyleItem.ProbeColor");
        assert_eq!(
            adopted["synonyms"],
            json!([{"language":"ru","content":"Исходный цвет"}])
        );
        assert_eq!(adopted["writable"], false);
        assert!(adopted["itemId"].is_null());
        let font = row("StyleItem.F_ProbeFont");
        assert_eq!(
            font["synonyms"],
            json!([{"language":"en","content":"Report font"}])
        );
        assert_eq!(font["kind"], "font");
        assert!(font["itemId"].is_null());
        for name in [
            "ActivityColor",
            "StyleItem.ProbeFont",
            "StyleItem.F_Unregistered",
        ] {
            assert!(row(name).get("synonyms").is_none(), "{name}");
        }
        if let Some(expected) = &previous {
            assert_eq!(items, expected);
        }
        previous = Some(items.clone());
        client.finish();
    }
}

#[test]
fn existing_style_font_has_separate_reviewed_rpc_edit() {
    let stand = style_stand();
    let body = stand.0.join("src/Styles/F_ReportStyle/Ext/Style.xml");
    let item_path = stand.0.join("src/StyleItems/F_ProbeFont.xml");
    let original = fs::read_to_string(&body).unwrap();
    let descriptor = fs::read(&item_path).unwrap();
    let current = original.replace("height=\"24\"", "height=\"24.0\"");
    fs::write(&body, &current).unwrap();
    for (minor, writable) in [(119, true), (120, false), (120, true)] {
        let mut client = Client::new(&stand.0, "ru");
        let hello = client.request("initialize", &json!({
            "apiVersion":{"major":1,"minor":minor},"client":{"name":"style","version":"1"},"allowPropertyEdits":writable
        }));
        assert_eq!(
            hello["capabilities"]["styleFontHeightOverride"] == true,
            minor == 120 && writable
        );
        let session = client.request("workspace/open", &json!({
            "start":{"value":stand.0,"encoding":"utf-8"},"selection":{"kind":"current"},"diskCache":false
        }));
        let project = &session["projects"][0];
        let mut args = json!({"sessionId":session["sessionId"],"projectId":project["projectId"],"generation":project["generation"],
            "styleId":"style:F_ReportStyle","itemId":"style-item:F_ProbeFont"});
        check_opted_in_font_rows(&mut client, &args, minor, writable);
        let read = "metadata/styleFontHeightOverride";
        let preview = "metadata/styleFontHeightOverridePreview";
        let apply = "metadata/styleFontHeightOverrideApply";
        if minor == 119 {
            assert_eq!(client.response(read, &args)["error"]["code"], -32601);
            client.finish();
            continue;
        }
        let state = client.request(read, &args);
        assert_eq!(state["writable"], writable);
        assert_eq!(state["value"], "24.0");
        args["snapshot"] = state["snapshot"].clone();
        args["value"] = "22,5".into();
        if !writable {
            assert_eq!(
                client.response(preview, &args)["error"]["data"]["kind"],
                "property_read_only"
            );
            assert!(client.response(apply, &args)["error"].is_object());
            client.finish();
            continue;
        }
        for bad in ["0", "72.1", "22.55", "#FFFFFF"] {
            args["value"] = bad.into();
            assert!(client.response(preview, &args)["error"].is_object());
        }
        args["value"] = "24,0".into();
        let noop = client.request(preview, &args);
        assert_eq!(noop["changed"], false);
        assert_eq!(noop["after"], "24.0");
        args["outputSnapshot"] = noop["outputSnapshot"].clone();
        assert_eq!(client.request(apply, &args)["changed"], false);
        assert_eq!(fs::read_to_string(&body).unwrap(), current);
        args["value"] = "22,5".into();
        let reviewed = client.request(preview, &args);
        assert_eq!(reviewed["after"], "22.5");
        assert_eq!(fs::read_to_string(&body).unwrap(), current);
        args["outputSnapshot"] = reviewed["outputSnapshot"].clone();
        fs::write(&body, format!("{current}<!-- external -->")).unwrap();
        assert!(client.response(apply, &args)["error"].is_object());
        fs::write(&body, &current).unwrap();
        assert_eq!(client.request(apply, &args)["changed"], true);
        assert_eq!(
            fs::read_to_string(&body).unwrap(),
            current.replace("height=\"24.0\"", "height=\"22.5\"")
        );
        assert_eq!(fs::read(&item_path).unwrap(), descriptor);
        client.finish();
    }
}

fn check_opted_in_font_rows(client: &mut Client, args: &Value, minor: u32, writable: bool) {
    let listing = "metadata/styleColorOverrides";
    let legacy = client.request(listing, args);
    let font_row = |result: &Value| {
        result["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["name"] == "StyleItem.F_ProbeFont")
            .unwrap()
            .clone()
    };
    assert!(font_row(&legacy).get("fontHeight").is_none());
    let mut with_font = args.clone();
    with_font["includeFontHeights"] = true.into();
    if minor == 119 {
        assert_eq!(
            client.response(listing, &with_font)["error"]["code"],
            -32601
        );
    } else {
        let rows = client.request(listing, &with_font);
        let row = font_row(&rows);
        assert_eq!(row["value"], Value::Null);
        assert_eq!(row["itemId"], Value::Null);
        assert_eq!(row["writable"], false);
        assert_eq!(
            row["fontHeight"],
            json!({
                "itemId":"style-item:F_ProbeFont","value":"24.0","writable":writable
            })
        );
        let mut stripped = rows;
        for row in stripped["items"].as_array_mut().unwrap() {
            row.as_object_mut().unwrap().remove("fontHeight");
        }
        assert_eq!(stripped, legacy);
    }
}

#[test]
fn style_font_and_rgb_share_write_conflicts_without_losing_changes() {
    let stand = style_stand();
    let body = stand.0.join("src/Styles/F_ReportStyle/Ext/Style.xml");
    let original = fs::read_to_string(&body).unwrap();
    let mut client = Client::new(&stand.0, "en");
    client.request("initialize", &json!({
        "apiVersion":{"major":1,"minor":120},"client":{"name":"style","version":"1"},"allowPropertyEdits":true
    }));
    let session = client.request("workspace/open", &json!({
        "start":{"value":stand.0,"encoding":"utf-8"},"selection":{"kind":"current"},"diskCache":false
    }));
    let project = &session["projects"][0];
    let mut font = json!({"sessionId":session["sessionId"],"projectId":project["projectId"],"generation":project["generation"],
        "styleId":"style:F_ReportStyle","itemId":"style-item:F_ProbeFont"});
    let mut color = font.clone();
    color["itemId"] = "style-item:F_ProbeColor".into();
    let font_read = "metadata/styleFontHeightOverride";
    let font_preview = "metadata/styleFontHeightOverridePreview";
    let font_apply = "metadata/styleFontHeightOverrideApply";
    let color_read = "metadata/styleColorOverride";
    let color_preview = "metadata/styleColorOverridePreview";
    let color_apply = "metadata/styleColorOverrideApply";
    let first = client.request(font_read, &font);
    color["snapshot"] = client.request(color_read, &color)["snapshot"].clone();
    color["value"] = "#BADA55".into();
    color["outputSnapshot"] = client.request(color_preview, &color)["outputSnapshot"].clone();
    let rgb_edit = client.request(color_apply, &color);
    let after_rgb = original.replace("#FF00FF", "#BADA55");
    assert_eq!(fs::read_to_string(&body).unwrap(), after_rgb);

    font["generation"] = rgb_edit["generation"].clone();
    let fresh = client.request(font_read, &font);
    assert_eq!(fresh["value"], first["value"]);
    assert_ne!(fresh["snapshot"], first["snapshot"]);
    font["snapshot"] = fresh["snapshot"].clone();
    font["value"] = "22,5".into();
    font["outputSnapshot"] = client.request(font_preview, &font)["outputSnapshot"].clone();
    let late_rgb = after_rgb.replace("#BADA55", "#AA1B2C");
    fs::write(&body, &late_rgb).unwrap();
    assert!(client.response(font_apply, &font)["error"].is_object());
    assert_eq!(fs::read_to_string(&body).unwrap(), late_rgb);
    let fresh = client.request(font_read, &font);
    assert_eq!(fresh["value"], first["value"]);
    font["snapshot"] = fresh["snapshot"].clone();
    font["outputSnapshot"] = client.request(font_preview, &font)["outputSnapshot"].clone();
    let font_edit = client.request(font_apply, &font);
    let after_font = late_rgb.replace("height=\"24\"", "height=\"22.5\"");
    assert_eq!(fs::read_to_string(&body).unwrap(), after_font);

    font["generation"] = font_edit["generation"].clone();
    let stale_original = first["value"].as_str().unwrap();
    let latest = client.request(font_read, &font);
    assert_eq!(latest["value"], "22.5");
    assert_ne!(latest["value"], stale_original);
    assert!(client.response(font_preview, &font)["error"].is_object());
    assert_eq!(fs::read_to_string(&body).unwrap(), after_font);
    client.finish();
}
