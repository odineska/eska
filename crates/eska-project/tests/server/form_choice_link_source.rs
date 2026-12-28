use std::fmt::Write as _;

use super::{Client, fs, json, support};

const MD: &str = "http://v8.1c.ru/8.3/MDClasses";
const INPUT: &str = "\u{feff}<Form xmlns='http://v8.1c.ru/8.3/xcf/logform' xmlns:r='http://v8.1c.ru/8.3/xcf/readable' xmlns:c='http://v8.1c.ru/8.1/data/enterprise/current-config' xmlns:v='http://v8.1c.ru/8.1/data/core' xmlns:s='http://www.w3.org/2001/XMLSchema-instance' xmlns:x='http://www.w3.org/2001/XMLSchema' version='2.20'><ChildItems><InputField name='Target' id='3'><DataPath>Object.Customer</DataPath><ChoiceParameterLinks><r:Link><r:Name>Отбор.Group</r:Name><r:DataPath s:type='x:string'>Object.Open</r:DataPath><r:ValueChange>DontChange</r:ValueChange></r:Link></ChoiceParameterLinks><ContextMenu id='4'/></InputField></ChildItems><Attributes><Attribute name='Object' id='1'><Type><v:Type>c:DocumentObject.Sale</v:Type></Type><MainAttribute>true</MainAttribute><UseAlways><Field>Object.Excluded</Field></UseAlways></Attribute></Attributes></Form>\r\n";

#[test]
fn form_choice_link_edits_only_a_declared_visible_source_on_the_same_document() {
    check_form_choice_link("Document", "Documents");
}

#[test]
fn catalog_form_choice_link_shares_the_verified_document_contract() {
    check_form_choice_link("Catalog", "Catalogs");
}

fn check_form_choice_link(kind: &str, directory: &str) {
    let form_id = format!("{}:Sale/form:Card", kind.to_ascii_lowercase());
    let input = INPUT.replace("DocumentObject.", &format!("{kind}Object."));
    let stand = support::TestDir::new();
    fs::write(
        stand.0.join("eska.toml"),
        "[project]\ntype='configuration'\n",
    )
    .unwrap();
    let src = stand.0.join("src");
    let doc = src.join(format!("{directory}/Sale.xml"));
    let form = src.join(format!("{directory}/Sale/Forms/Card/Ext/Form.xml"));
    fs::create_dir_all(form.parent().unwrap()).unwrap();
    fs::write(src.join("Configuration.xml"),format!("<MetaDataObject xmlns='{MD}' version='2.20'><Configuration uuid='11111111-1111-4111-8111-111111111111'><Properties><Name>Demo</Name></Properties><ChildObjects><{kind}>Sale</{kind}></ChildObjects></Configuration></MetaDataObject>")).unwrap();
    let mut attributes = String::new();
    for (i, (name, ty)) in [
        ("Customer", "c:CatalogRef.Customers"),
        ("Open", "x:string"),
        ("Another", "x:string"),
        ("Excluded", "x:string"),
        ("NumberValue", "x:decimal"),
    ]
    .into_iter()
    .enumerate()
    {
        write!(attributes, "<Attribute uuid='33333333-3333-4333-8333-33333333333{i}'><Properties><Name>{name}</Name><Type><v:Type>{ty}</v:Type></Type></Properties></Attribute>").unwrap();
    }
    let descriptor = format!(
        "<MetaDataObject xmlns='{MD}' xmlns:c='http://v8.1c.ru/8.1/data/enterprise/current-config' xmlns:v='http://v8.1c.ru/8.1/data/core' xmlns:x='http://www.w3.org/2001/XMLSchema' version='2.20'><{kind} uuid='22222222-2222-4222-8222-222222222222'><Properties><Name>Sale</Name></Properties><ChildObjects>{attributes}<Form>Card</Form></ChildObjects></{kind}></MetaDataObject>"
    );
    fs::write(&doc, &descriptor).unwrap();
    fs::write(src.join(format!("{directory}/Sale/Forms/Card.xml")), format!("<MetaDataObject xmlns='{MD}' version='2.20'><Form uuid='44444444-4444-4444-8444-444444444444'><Properties><Name>Card</Name></Properties></Form></MetaDataObject>")).unwrap();
    fs::write(&form, &input).unwrap();

    for minor in [128, 129] {
        let mut client = Client::new(&stand.0, "en");
        let hello = client.request("initialize", &json!({"apiVersion":{"major":1,"minor":minor},"client":{"name":"choice-link","version":"1"},"allowPropertyEdits":true}));
        assert_eq!(
            hello["capabilities"]["formChoiceLinkSource"].as_bool(),
            (minor == 129).then_some(true)
        );
        let session = client.request("workspace/open", &json!({"start":{"value":stand.0,"encoding":"utf-8"},"selection":{"kind":"current"},"diskCache":false}));
        let project = &session["projects"][0];
        let mut args = json!({"sessionId":session["sessionId"],"projectId":project["projectId"],"generation":project["generation"],"form":form_id});
        let usual = client.request("metadata/formEditSchema", &args);
        assert!(usual.get("choiceLinks").is_none());
        args["includeChoiceLinks"] = json!(true);
        let mut operation = json!({"kind":"setChoiceLinkSource","target":{"kind":"element","id":3},"parameter":"Отбор.Group","source":"Object.Another"});
        let mut edit = args.clone();
        edit["request"] =
            json!({"form":form_id,"snapshot":usual["snapshot"],"operations":[operation.clone()]});
        if minor == 128 {
            assert_eq!(
                client.response("metadata/formEditSchema", &args)["error"]["code"],
                -32602
            );
            assert_eq!(
                client.response("metadata/previewFormEdit", &edit)["error"]["code"],
                -32602
            );
            client.finish();
            continue;
        }
        let schema = client.request("metadata/formEditSchema", &args);
        assert_eq!(
            schema["choiceLinks"][0]["sources"],
            json!(["Object.Another", "Object.Open"])
        );
        assert_eq!(schema["choiceLinks"][0]["source"], "Object.Open");
        for unavailable in [
            "Object.Excluded",
            "Object.NumberValue",
            "Object.Customer",
            "Other.Open",
            "Object.Missing",
        ] {
            operation["source"] = json!(unavailable);
            let mut invalid = edit.clone();
            invalid["request"]["operations"] = json!([operation.clone()]);
            assert!(
                client.response("metadata/previewFormEdit", &invalid)["error"].is_object(),
                "{unavailable}"
            );
        }
        let plan = client.request("metadata/previewFormEdit", &edit);
        assert_eq!(fs::read_to_string(&form).unwrap(), input);
        let mut apply = args.clone();
        apply["prepared"] = plan["prepared"].clone();
        fs::write(&doc, format!("{descriptor}\n")).unwrap();
        assert!(client.response("metadata/applyFormEdit", &apply)["error"].is_object());
        assert_eq!(fs::read_to_string(&form).unwrap(), input);
        fs::write(&doc, &descriptor).unwrap();
        let applied = client.request("metadata/applyFormEdit", &apply);
        args["generation"] = applied["generation"].clone();
        assert_eq!(
            fs::read_to_string(&form).unwrap(),
            input.replace("Object.Open", "Object.Another")
        );
        check_removal(&mut client, &args, &form, &doc, &descriptor, &form_id);
        client.finish();
    }
}

fn check_removal(
    client: &mut Client,
    args: &serde_json::Value,
    form: &std::path::Path,
    doc: &std::path::Path,
    descriptor: &str,
    form_id: &str,
) {
    let schema = client.request("metadata/formEditSchema", args);
    assert_eq!(schema["choiceLinks"][0]["removable"], true);
    let mut remove = args.clone();
    let remove_op = json!({"kind":"removeChoiceLink","target":{"kind":"element","id":3},"parameter":"Отбор.Group"});
    remove["request"] =
        json!({"form":form_id,"snapshot":schema["snapshot"],"operations":[remove_op]});
    let updated = fs::read_to_string(form).unwrap();
    let mut wrong = remove.clone();
    wrong["request"]["operations"][0]["parameter"] = json!("Отбор.Other");
    assert!(client.response("metadata/previewFormEdit", &wrong)["error"].is_object());
    let mut mixed = remove.clone();
    mixed["request"]["operations"].as_array_mut().unwrap()
        .insert(0, json!({"kind":"setChoiceLinkSource","target":{"kind":"element","id":3},"parameter":"Отбор.Group","source":"Object.Open"}));
    assert!(client.response("metadata/previewFormEdit", &mixed)["error"].is_object());
    let commented = updated.replace("<r:Link>", "<!-- keep --> <r:Link>");
    fs::write(form, &commented).unwrap();
    let commented_schema = client.request("metadata/formEditSchema", args);
    assert_eq!(commented_schema["choiceLinks"][0]["removable"], false);
    let mut annotated = remove.clone();
    annotated["request"]["snapshot"] = commented_schema["snapshot"].clone();
    assert!(client.response("metadata/previewFormEdit", &annotated)["error"].is_object());
    assert_eq!(fs::read_to_string(form).unwrap(), commented);
    fs::write(form, &updated).unwrap();
    let plan = client.request("metadata/previewFormEdit", &remove);
    assert_eq!(fs::read_to_string(form).unwrap(), updated);
    let mut apply = args.clone();
    apply["prepared"] = plan["prepared"].clone();
    client.request("metadata/applyFormEdit", &apply);
    let start = updated.find("<ChoiceParameterLinks>").unwrap();
    let end = updated.find("</ChoiceParameterLinks>").unwrap() + "</ChoiceParameterLinks>".len();
    assert_eq!(
        fs::read_to_string(form).unwrap(),
        format!("{}{}", &updated[..start], &updated[end..])
    );
    assert_eq!(fs::read_to_string(doc).unwrap(), descriptor);
}

#[test]
fn add_form_choice_link_checks_native_fallback_and_both_descriptors() {
    check_add_form_choice_link(choice_add_stand(false), "2.20");
}

#[test]
fn nested_clear_choice_link_requires_exact_reference_type_and_preserves_policy() {
    check_add_form_choice_link(choice_add_stand(true), "2.20");
}

#[test]
fn xml_222_document_choice_link_preserves_fixed_filter_and_rejects_mixed_profiles() {
    check_add_form_choice_link(choice_add_stand(false), "2.22");
}

#[test]
fn xml_220_root_field_without_quick_choice_links_without_adding_quick_choice() {
    let mut fixture = choice_add_stand(false);
    fixture.blank = fixture.blank.replace("<QuickChoice>true</QuickChoice>", "");
    fs::write(&fixture.form, &fixture.blank).unwrap();
    check_add_form_choice_link(fixture, "2.20");
}

#[test]
fn catalog_form_choice_addition_uses_a_fallback_from_that_catalog() {
    for quick in [false, true] {
        let mut fixture = choice_add_stand_for("Catalog", false);
        if !quick {
            fixture.blank = fixture.blank.replace("<QuickChoice>true</QuickChoice>", "");
            fs::write(&fixture.form, &fixture.blank).unwrap();
        }
        check_add_form_choice_link(fixture, "2.20");
    }
}

struct ChoiceAddStand {
    kind: &'static str,
    stand: support::TestDir,
    form: std::path::PathBuf,
    owner: std::path::PathBuf,
    catalog: std::path::PathBuf,
    blank: String,
    doc: String,
    customer: String,
    policy: &'static str,
}

fn choice_add_stand(clear: bool) -> ChoiceAddStand {
    choice_add_stand_for("Document", clear)
}

fn choice_add_stand_for(kind: &'static str, clear: bool) -> ChoiceAddStand {
    let stand = support::TestDir::new();
    fs::write(
        stand.0.join("eska.toml"),
        "[project]\ntype='configuration'\n",
    )
    .unwrap();
    let src = stand.0.join("src");
    let form = src.join(format!("{kind}s/Sale/Forms/Card/Ext/Form.xml"));
    let owner = src.join(format!("{kind}s/Sale.xml"));
    let catalog = src.join("Catalogs/Customers.xml");
    fs::create_dir_all(form.parent().unwrap()).unwrap();
    fs::create_dir_all(catalog.parent().unwrap()).unwrap();
    fs::write(src.join("Configuration.xml"),format!("<MetaDataObject xmlns='{MD}' version='2.20'><Configuration uuid='11111111-1111-4111-8111-111111111111'><Properties><Name>Demo</Name></Properties><ChildObjects><{kind}>Sale</{kind}><Catalog>Customers</Catalog></ChildObjects></Configuration></MetaDataObject>")).unwrap();
    fs::write(src.join(format!("{kind}s/Sale/Forms/Card.xml")), format!("<MetaDataObject xmlns='{MD}' version='2.20'><Form uuid='44444444-4444-4444-8444-444444444444'><Properties><Name>Card</Name></Properties></Form></MetaDataObject>")).unwrap();
    let header = format!(
        "<MetaDataObject xmlns='{MD}' xmlns:c='http://v8.1c.ru/8.1/data/enterprise/current-config' xmlns:v='http://v8.1c.ru/8.1/data/core' xmlns:xr='http://v8.1c.ru/8.3/xcf/readable' xmlns:xs='http://www.w3.org/2001/XMLSchema' xmlns:xsi='http://www.w3.org/2001/XMLSchema-instance' version='2.20'>"
    );
    let attr = |n: u8, name: &str, ty: &str, rest: &str| {
        format!(
            "<Attribute uuid='33333333-3333-4333-8333-33333333333{n}'><Properties><Name>{name}</Name><Type><v:Type>{ty}</v:Type></Type>{rest}</Properties></Attribute>"
        )
    };
    let fallback = "<ChoiceParameterLinks><xr:Link><xr:Name>Отбор.Group</xr:Name><xr:DataPath xsi:type='xs:string'>Document.Sale.Attribute.Open</xr:DataPath><xr:ValueChange>DontChange</xr:ValueChange></xr:Link></ChoiceParameterLinks>";
    let policy = if clear { "Clear" } else { "DontChange" };
    let filter_type = if clear {
        "c:CatalogRef.Groups"
    } else {
        "xs:string"
    };
    let fallback = fallback
        .replace("Document.", &format!("{kind}."))
        .replace("DontChange", policy);
    let doc = format!(
        "{header}<{kind} uuid='22222222-2222-4222-8222-222222222222'><Properties><Name>Sale</Name></Properties><ChildObjects>{}{}{}<Form>Card</Form></ChildObjects></{kind}></MetaDataObject>",
        attr(1, "Customer", "c:CatalogRef.Customers", &fallback),
        attr(2, "Open", filter_type, ""),
        format_args!(
            "{}{}",
            attr(3, "Another", filter_type, ""),
            attr(
                5,
                "Wrong",
                if clear {
                    "c:CatalogRef.Other"
                } else {
                    "x:decimal"
                },
                ""
            )
        )
    );
    let customer = format!(
        "{header}<Catalog uuid='55555555-5555-4555-8555-555555555555'><Properties><Name>Customers</Name></Properties><ChildObjects>{}</ChildObjects></Catalog></MetaDataObject>",
        attr(4, "Group", filter_type, "")
    );
    fs::write(&owner, &doc).unwrap();
    fs::write(&catalog, &customer).unwrap();
    let mut blank = blank_choice_control().replace("DocumentObject.", &format!("{kind}Object."));
    if clear {
        blank = blank
            .replace("<QuickChoice>true</QuickChoice>", "")
            .replace(
                "<ChildItems>",
                "<ChildItems><UsualGroup name='Group' id='10'><ChildItems>",
            )
            .replace(
                "</ChildItems><Attributes>",
                "</ChildItems></UsualGroup></ChildItems><Attributes>",
            );
    }
    fs::write(&form, &blank).unwrap();
    ChoiceAddStand {
        kind,
        stand,
        form,
        owner,
        catalog,
        blank,
        doc,
        customer,
        policy,
    }
}

fn check_choice_link_contract(basic: &serde_json::Value, minor: u32) {
    let contract = &basic["requestSchemas"]["form-edit"];
    let variants = contract["$defs"]["formOperation"]["oneOf"]
        .as_array()
        .unwrap();
    let advertised = |kind: &str| {
        variants
            .iter()
            .any(|op| op["properties"]["kind"]["const"] == kind)
    };
    assert!(advertised("removeChoiceLink"));
    assert!(advertised("setChoiceLinkSource"));
    assert_eq!(advertised("addChoiceLink"), minor >= 130);
}

fn check_add_form_choice_link(mut fixture: ChoiceAddStand, xml_version: &str) {
    let clear = fixture.policy == "Clear";
    if xml_version == "2.22" {
        convert_choice_test_to_222(&mut fixture);
    }
    let ChoiceAddStand {
        kind,
        stand,
        form,
        owner,
        catalog,
        blank,
        doc,
        customer,
        policy,
    } = fixture;
    let form_id = format!("{}:Sale/form:Card", kind.to_ascii_lowercase());
    for minor in [129, 130] {
        let (mut client, mut args) = choice_add_client(&stand, &form_id, minor);
        let basic = client.request("metadata/formEditSchema", &args);
        assert!(basic.get("choiceLinkAdds").is_none());
        check_choice_link_contract(&basic, minor);
        let mut edit = args.clone();
        edit["request"] = json!({"form":form_id,"snapshot":basic["snapshot"],"operations":[{"kind":"addChoiceLink","target":{"kind":"element","id":3},"parameter":"Отбор.Group","source":"Object.Another"}]});
        args["includeChoiceLinkAdds"] = json!(true);
        if minor == 129 {
            assert_eq!(
                client.response("metadata/formEditSchema", &args)["error"]["code"],
                -32602
            );
            assert_eq!(
                client.response("metadata/previewFormEdit", &edit)["error"]["code"],
                -32602
            );
        } else {
            let schema = client.request("metadata/formEditSchema", &args);
            assert_eq!(
                schema["choiceLinkAdds"][0]["sources"],
                json!(["Object.Another", "Object.Open"])
            );
            let mut invalid = edit.clone();
            invalid["request"]["operations"][0]["parameter"] = json!("Отбор.Missing");
            assert!(client.response("metadata/previewFormEdit", &invalid)["error"].is_object());
            if kind == "Catalog" {
                check_catalog_choice_boundaries(
                    &mut client,
                    &args,
                    &edit,
                    [(&owner, &doc), (&form, &blank)],
                );
            }
            if xml_version == "2.22" {
                check_mixed_choice_versions(
                    &mut client,
                    &args,
                    &edit,
                    [(&owner, &doc), (&catalog, &customer), (&form, &blank)],
                );
            }
            if clear {
                check_clear_rejections(
                    &mut client,
                    &args,
                    &edit,
                    [&catalog, &owner, &form],
                    [&customer, &doc, &blank],
                );
            }
            let plan = client.request("metadata/previewFormEdit", &edit);
            let mut apply = args.clone();
            apply["prepared"] = plan["prepared"].clone();
            assert_eq!(fs::read_to_string(&form).unwrap(), blank);
            check_changed_choice_descriptors(
                &mut client,
                &apply,
                [(&catalog, &customer), (&owner, &doc)],
                (&form, &blank),
            );
            let applied = client.request("metadata/applyFormEdit", &apply);
            let saved = fs::read_to_string(&form).unwrap();
            assert_exact_choice_insertion(&saved, &blank, policy);
            assert_eq!(fs::read_to_string(&owner).unwrap(), doc);
            if clear || xml_version == "2.22" {
                args["generation"] = applied["generation"].clone();
                check_choice_edit_and_removal(
                    &mut client,
                    args,
                    &catalog,
                    &customer,
                    &form,
                    &saved,
                    &blank,
                );
                assert_eq!(fs::read_to_string(&owner).unwrap(), doc);
            }
        }
        client.finish();
    }
}

fn choice_add_client(
    stand: &support::TestDir,
    form_id: &str,
    minor: u32,
) -> (Client, serde_json::Value) {
    let mut client = Client::new(&stand.0, "en");
    let hello=client.request("initialize",&json!({"apiVersion":{"major":1,"minor":minor},"client":{"name":"choice-add","version":"1"},"allowPropertyEdits":true}));
    assert_eq!(
        hello["capabilities"]["formChoiceLinkAdd"].as_bool(),
        (minor == 130).then_some(true)
    );
    let session = client.request("workspace/open", &json!({"start":{"value":stand.0,"encoding":"utf-8"},"selection":{"kind":"current"},"diskCache":false}));
    let project = &session["projects"][0];
    let args = json!({"sessionId":session["sessionId"],"projectId":project["projectId"],"generation":project["generation"],"form":form_id});
    (client, args)
}

fn check_changed_choice_descriptors(
    client: &mut Client,
    apply: &serde_json::Value,
    descriptors: [(&std::path::Path, &str); 2],
    (form, blank): (&std::path::Path, &str),
) {
    for (path, xml) in descriptors {
        fs::write(path, format!("{xml}\n")).unwrap();
        assert!(client.response("metadata/applyFormEdit", apply)["error"].is_object());
        assert_eq!(fs::read_to_string(form).unwrap(), blank);
        fs::write(path, xml).unwrap();
    }
}

fn check_catalog_choice_boundaries(
    client: &mut Client,
    args: &serde_json::Value,
    edit: &serde_json::Value,
    [(owner, doc), (form, blank)]: [(&std::path::Path, &str); 2],
) {
    let foreign = doc.replace("Catalog.Sale.Attribute.", "Document.Sale.Attribute.");
    fs::write(owner, foreign).unwrap();
    assert!(
        client
            .request("metadata/formEditSchema", args)
            .get("choiceLinkAdds")
            .is_none()
    );
    assert!(client.response("metadata/previewFormEdit", edit)["error"].is_object());
    fs::write(owner, doc).unwrap();
    let other_version = blank.replace("version='2.20'", "version='2.22'");
    fs::write(form, other_version).unwrap();
    assert!(
        client
            .request("metadata/formEditSchema", args)
            .get("choiceLinkAdds")
            .is_none()
    );
    fs::write(form, blank).unwrap();
}

fn assert_exact_choice_insertion(saved: &str, blank: &str, policy: &str) {
    let a = saved.find("<ChoiceParameterLinks>").unwrap();
    let b = saved.find("</ChoiceParameterLinks>").unwrap() + "</ChoiceParameterLinks>".len();
    assert!(saved[a..b].contains("Object.Another"));
    assert!(saved[a..b].contains(&format!("<xr:ValueChange>{policy}</xr:ValueChange>")));
    let remainder = saved[b..]
        .strip_prefix("\r\n\t")
        .unwrap_or_else(|| &saved[b..]);
    assert_eq!(format!("{}{}", &saved[..a], remainder), blank);
}

fn convert_choice_test_to_222(fixture: &mut ChoiceAddStand) {
    let src = fixture.stand.0.join("src");

    for path in [
        src.join("Configuration.xml"),
        src.join("Documents/Sale/Forms/Card.xml"),
    ] {
        let xml = fs::read_to_string(&path).unwrap().replace("2.20", "2.22");
        fs::write(path, xml).unwrap();
    }
    fixture.blank = fixture
        .blank
        .replace("2.20", "2.22")
        .replace("<ContextMenu id='4'/>", "\r\n\t<ContextMenu id='4'/>");
    fixture.doc = fixture.doc.replace("2.20", "2.22").replace("</ChoiceParameterLinks>", concat!(
            "</ChoiceParameterLinks><ChoiceParameters xmlns:app='http://v8.1c.ru/8.2/managed-application/core'>",
            "<app:item name='Отбор.Group'><app:value xsi:type='xs:string'>A</app:value></app:item></ChoiceParameters>"
        ));
    fixture.customer = fixture.customer.replace("2.20", "2.22");
    for (path, xml) in [
        (&fixture.form, &fixture.blank),
        (&fixture.owner, &fixture.doc),
        (&fixture.catalog, &fixture.customer),
    ] {
        fs::write(path, xml).unwrap();
    }
}

fn check_mixed_choice_versions(
    client: &mut Client,
    args: &serde_json::Value,
    edit: &serde_json::Value,
    inputs: [(&std::path::Path, &str); 3],
) {
    for (path, xml) in inputs {
        fs::write(path, xml.replace("2.22", "2.21")).unwrap();
        assert!(
            client
                .request("metadata/formEditSchema", args)
                .get("choiceLinkAdds")
                .is_none()
        );
        assert!(client.response("metadata/previewFormEdit", edit)["error"].is_object());
        fs::write(path, xml).unwrap();
    }
    let (form, baseline) = inputs[2];
    fs::write(
        form,
        baseline.replace("<QuickChoice>true</QuickChoice>", ""),
    )
    .unwrap();
    assert!(
        client
            .request("metadata/formEditSchema", args)
            .get("choiceLinkAdds")
            .is_none()
    );
    assert!(client.response("metadata/previewFormEdit", edit)["error"].is_object());
    fs::write(form, baseline).unwrap();
}

fn check_clear_rejections(
    client: &mut Client,
    args: &serde_json::Value,
    edit: &serde_json::Value,
    [catalog, owner, form]: [&std::path::Path; 3],
    [customer, doc, blank]: [&str; 3],
) {
    let mut wrong = edit.clone();
    wrong["request"]["operations"][0]["source"] = json!("Object.Wrong");
    assert!(client.response("metadata/previewFormEdit", &wrong)["error"].is_object());
    for (path, alternative, original) in [
        (
            catalog,
            customer.replace("c:CatalogRef.Groups", "c:CatalogRef.Other"),
            customer,
        ),
        (owner, doc.replace(">Clear<", ">DontChange<"), doc),
        (form, blank.replace("UsualGroup", "Table"), blank),
    ] {
        fs::write(path, alternative).unwrap();
        assert!(
            client
                .request("metadata/formEditSchema", args)
                .get("choiceLinkAdds")
                .is_none()
        );
        fs::write(path, original).unwrap();
    }
    let duplicate = blank.replace(
        "<UsualGroup name='Group' id='10'>",
        "<UsualGroup name='Group' id='3'>",
    );
    fs::write(form, duplicate).unwrap();
    assert_eq!(
        client.response("metadata/formEditSchema", args)["error"]["data"]["details"]["reason"],
        "ambiguous_structure"
    );
    fs::write(form, blank).unwrap();
}

fn check_choice_edit_and_removal(
    client: &mut Client,
    mut args: serde_json::Value,
    catalog: &std::path::Path,
    customer: &str,
    form: &std::path::Path,
    saved: &str,
    blank: &str,
) {
    args["includeChoiceLinks"] = json!(true);
    let linked = client.request("metadata/formEditSchema", &args);
    assert_eq!(
        linked["choiceLinks"][0]["policy"].as_str(),
        saved.contains(">Clear</xr:ValueChange>").then_some("clear"),
    );
    assert_eq!(
        linked["choiceLinks"][0]["sources"],
        json!(["Object.Another", "Object.Open"])
    );
    let mut edit = args.clone();
    edit["request"] = json!({"form":"document:Sale/form:Card","snapshot":linked["snapshot"],"operations":[{"kind":"setChoiceLinkSource","target":{"kind":"element","id":3},"parameter":"Отбор.Group","source":"Object.Open"}]});
    let plan = client.request("metadata/previewFormEdit", &edit);
    let mut apply = args.clone();
    apply["prepared"] = plan["prepared"].clone();
    let applied = client.request("metadata/applyFormEdit", &apply);
    args["generation"] = applied["generation"].clone();
    let edited = saved.replace("Object.Another</xr:DataPath>", "Object.Open</xr:DataPath>");
    assert_eq!(fs::read_to_string(form).unwrap(), edited);
    let linked = client.request("metadata/formEditSchema", &args);
    let mut remove = args.clone();
    remove["request"] = json!({"form":"document:Sale/form:Card","snapshot":linked["snapshot"],"operations":[{"kind":"removeChoiceLink","target":{"kind":"element","id":3},"parameter":"Отбор.Group"}]});
    let plan = client.request("metadata/previewFormEdit", &remove);
    let mut apply = args.clone();
    apply["prepared"] = plan["prepared"].clone();
    fs::write(catalog, format!("{customer}\n")).unwrap();
    assert!(client.response("metadata/applyFormEdit", &apply)["error"].is_object());
    assert_eq!(fs::read_to_string(form).unwrap(), edited);
    fs::write(catalog, customer).unwrap();
    client.request("metadata/applyFormEdit", &apply);
    assert_eq!(fs::read_to_string(form).unwrap(), blank);
}

fn blank_choice_control() -> String {
    let start = INPUT.find("<ChoiceParameterLinks>").unwrap();
    let end = INPUT.find("</ChoiceParameterLinks>").unwrap() + "</ChoiceParameterLinks>".len();
    format!(
        "{}<QuickChoice>true</QuickChoice>{}",
        &INPUT[..start],
        &INPUT[end..]
    )
    .replace(
        "<ContextMenu id='4'/>",
        "<ContextMenu id='4'/><ExtendedTooltip id='5'/>",
    )
    .replace("xmlns:r=", "xmlns:xr=")
    .replace("xmlns:s=", "xmlns:xsi=")
    .replace("xmlns:x=", "xmlns:xs=")
}

#[test]
fn standard_owner_requires_the_one_declared_owner_and_guards_apply() {
    check_standard_owner(false, false);
}

#[test]
fn hierarchical_choice_owner_preserves_enter_on_input_and_rejects_folder_hierarchy() {
    check_standard_owner(true, false);
}

#[test]
fn owner_choice_preserves_existing_on_change_and_rejects_other_event_shapes() {
    check_standard_owner(true, true);
}

fn owner_choice_variation(fixture: &mut ChoiceAddStand, hierarchical: bool) -> &'static str {
    if hierarchical {
        fixture.blank = fixture.blank.replace(
            "<ContextMenu id='4'/>",
            "<EditMode>EnterOnInput</EditMode><ContextMenu id='4'/>",
        );
        fs::write(&fixture.form, &fixture.blank).unwrap();
        "<Hierarchical>true</Hierarchical><HierarchyType>HierarchyOfItems</HierarchyType>"
    } else {
        "<Hierarchical>false</Hierarchical>"
    }
}

fn set_up_standard_owner(
    fixture: &ChoiceAddStand,
    hierarchy: &str,
) -> (std::path::PathBuf, String, String, String, &'static str) {
    let src = fixture.stand.0.join("src");
    let config_path = src.join("Configuration.xml");
    let config = fs::read_to_string(&config_path).unwrap().replace(
        "</ChildObjects>",
        "<Catalog>Groups</Catalog><Catalog>Other</Catalog></ChildObjects>",
    );
    fs::write(&config_path, &config).unwrap();
    let owner_path = src.join("Catalogs/Groups.xml");
    let catalog_descriptor = |name: &str, id| {
        format!(
            "<MetaDataObject xmlns='{MD}' version='2.20'><Catalog uuid='44444444-4444-4444-8444-44444444444{id}'><Properties><Name>{name}</Name><Hierarchical>false</Hierarchical><Owners/></Properties><ChildObjects/></Catalog></MetaDataObject>"
        )
    };
    let groups = catalog_descriptor("Groups", 1);
    fs::write(&owner_path, &groups).unwrap();
    fs::write(
        src.join("Catalogs/Other.xml"),
        catalog_descriptor("Other", 2),
    )
    .unwrap();

    let member = "<xr:Item xsi:type='xr:MDObjectRef'>Catalog.Groups</xr:Item>";
    let properties = format!(
        "{hierarchy}<SubordinationUse>ToItems</SubordinationUse><Owners>{member}</Owners></Properties>"
    );
    let target = fixture
        .customer
        .replacen("</Properties>", &properties, 1)
        .replace("<Name>Group</Name>", "<Name>Unrelated</Name>");
    let document = fixture.doc.replace("Отбор.Group", "Отбор.Владелец");
    fs::write(&fixture.owner, &document).unwrap();
    fs::write(&fixture.catalog, &target).unwrap();

    (owner_path, groups, target, document, member)
}

fn check_unsupported_event_shapes(
    fixture: &ChoiceAddStand,
    client: &mut Client,
    args: &serde_json::Value,
    event: &str,
) {
    for malformed in [
        event.replace("OnChange", "StartChoice"),
        format!("{event}{event}"),
        event.replace("ObserveCustomer", "Foo.Bar"),
        event.replace("</Event>", "<!-- keep --> </Event>"),
        event
            .replace("<Event ", "<xr:Event ")
            .replace("</Event>", "</xr:Event>"),
        event.replace("name=", "id='7' name="),
    ] {
        fs::write(&fixture.form, fixture.blank.replace(event, &malformed)).unwrap();
        assert!(
            client
                .request("metadata/formEditSchema", args)
                .get("choiceLinkAdds")
                .is_none()
        );
    }
    fs::write(&fixture.form, &fixture.blank).unwrap();
}

fn check_standard_owner(hierarchical: bool, with_event: bool) {
    let mut fixture = choice_add_stand(true);
    let hierarchy = owner_choice_variation(&mut fixture, hierarchical);
    let event = "<Event name='OnChange'>ObserveCustomer</Event>";
    if with_event {
        fixture.blank = fixture.blank.replacen(
            "<ExtendedTooltip id='5'/>",
            &format!("<ExtendedTooltip id='5'/><Events>{event}</Events>"),
            1,
        );
        fs::write(&fixture.form, &fixture.blank).unwrap();
    }
    let (owner_path, groups, target, document, member) = set_up_standard_owner(&fixture, hierarchy);

    let mut client = Client::new(&fixture.stand.0, "en");
    client.request("initialize", &json!({"apiVersion":{"major":1,"minor":130},"client":{"name":"choice-owner","version":"1"},"allowPropertyEdits":true}));
    let session = client.request("workspace/open", &json!({"start":{"value":fixture.stand.0,"encoding":"utf-8"},"selection":{"kind":"current"},"diskCache":false}));
    let project = &session["projects"][0];
    let form = "document:Sale/form:Card";
    let args = json!({"sessionId":session["sessionId"],"projectId":project["projectId"],"generation":project["generation"],"form":form,"includeChoiceLinkAdds":true,"includeChoiceLinks":true});
    let schema = client.request("metadata/formEditSchema", &args);
    let rows = schema["choiceLinkAdds"].as_array().unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["parameter"], "Отбор.Владелец");
    assert_eq!(rows[0]["sources"], json!(["Object.Another", "Object.Open"]));
    let mut edit = args.clone();
    edit["request"] = json!({"form":form,"snapshot":schema["snapshot"],"operations":[{"kind":"addChoiceLink","target":{"kind":"element","id":3},"parameter":"Отбор.Владелец","source":"Object.Another"}]});
    let plan = client.request("metadata/previewFormEdit", &edit);
    let mut apply = args.clone();
    apply["prepared"] = plan["prepared"].clone();
    assert_eq!(fs::read_to_string(&fixture.form).unwrap(), fixture.blank);

    if with_event {
        check_unsupported_event_shapes(&fixture, &mut client, &args, event);
    }

    let different = member.replace("Catalog.Groups", "Catalog.Other");
    for invalid in [
        target.replace(member, &different),
        target.replace(member, &format!("{member}{different}")),
        target.replace("xr:MDObjectRef", "v:MDObjectRef"),
        target.replace("xr:Item", "v:Item"),
        target.replace("<Name>Unrelated</Name>", "<Name>ВЛАДЕЛЕЦ</Name>"),
        target.replace(hierarchy, "<Hierarchical>true</Hierarchical><HierarchyType>HierarchyFoldersAndItems</HierarchyType>"),
    ] {
        fs::write(&fixture.catalog, invalid).unwrap();
        assert!(
            client
                .request("metadata/formEditSchema", &args)
                .get("choiceLinkAdds")
                .is_none()
        );
        assert!(client.response("metadata/applyFormEdit", &apply)["error"].is_object());
        assert_eq!(fs::read_to_string(&fixture.form).unwrap(), fixture.blank);
    }
    fs::write(&fixture.catalog, &target).unwrap();
    fs::write(&owner_path, groups.replace(">false<", ">true<")).unwrap();
    assert!(
        client
            .request("metadata/formEditSchema", &args)
            .get("choiceLinkAdds")
            .is_none()
    );
    assert!(client.response("metadata/applyFormEdit", &apply)["error"].is_object());
    assert_eq!(fs::read_to_string(&fixture.form).unwrap(), fixture.blank);
    fs::write(&owner_path, &groups).unwrap();
    for invalid in ["Отбор.Owner", "Отбор.владелец"] {
        fs::write(&fixture.owner, document.replace("Отбор.Владелец", invalid)).unwrap();
        assert!(
            client
                .request("metadata/formEditSchema", &args)
                .get("choiceLinkAdds")
                .is_none()
        );
    }
    fs::write(&fixture.owner, &document).unwrap();
    let applied = client.request("metadata/applyFormEdit", &apply);
    let mut args = args;
    args["generation"] = applied["generation"].clone();
    let current = client.request("metadata/formEditSchema", &args);
    assert_eq!(current["choiceLinks"][0]["parameter"], "Отбор.Владелец");
    assert_eq!(current["choiceLinks"][0]["source"], "Object.Another");
    assert_eq!(fs::read_to_string(&fixture.owner).unwrap(), document);
    assert_eq!(fs::read_to_string(&fixture.catalog).unwrap(), target);
    assert_eq!(fs::read_to_string(&owner_path).unwrap(), groups);
    if with_event {
        let actual = fs::read_to_string(&fixture.form).unwrap();
        assert!(actual.contains(&format!("<Events>{event}</Events>")));
        let start = actual.find("<ChoiceParameterLinks>").unwrap();
        let end = actual.find("</ChoiceParameterLinks>").unwrap() + "</ChoiceParameterLinks>".len();
        assert_eq!(
            format!("{}{}", &actual[..start], &actual[end..]),
            fixture.blank
        );
    }

    client.finish();
}
