use super::*;

#[path = "constructors/dcs.rs"]
mod dcs;
#[path = "constructors/having.rs"]
mod having;
#[path = "constructors/packages.rs"]
mod packages;
#[path = "constructors/total_sections.rs"]
mod total_sections;

const DRAFT: &str = "SELECT A, // keep 😀\n B FROM T;\nDROP Temp";

/// The same application overlay and related chart reach both localized clients without adapter schema rules.
#[test]
fn catalog_rpc_composes_base_and_extension_schemas_independently_of_locale() {
    let (directory, old_root, private) = source_fixture();
    let root = directory.0.join("base");
    fs::rename(old_root, &root).unwrap();
    fs::write(
        root.join("eska.toml"),
        "[project]\nname='base'\ntype='configuration'\nsource='src'\n",
    )
    .unwrap();
    let extension = directory.0.join("extension");
    fs::create_dir_all(extension.join("src/AccountingRegisters")).unwrap();
    fs::write(
        extension.join("eska.toml"),
        "[project]\nname='extension'\ntype='extension'\nsource='src'\n",
    )
    .unwrap();
    fs::write(extension.join("src/Configuration.xml"), "<MetaDataObject xmlns='http://v8.1c.ru/8.3/MDClasses'><Configuration uuid='33333333-3333-3333-3333-333333333333'><Properties><Name>Extension</Name><ConfigurationExtensionPurpose>Patch</ConfigurationExtensionPurpose></Properties><ChildObjects><AccountingRegister>Ledger</AccountingRegister></ChildObjects></Configuration></MetaDataObject>").unwrap();
    fs::write(
        directory.0.join("eska.toml"),
        "[workspace]\n[workspace.members.main]\nconfiguration='base'\nextensions=[{path='extension'}]\n",
    )
    .unwrap();
    let config = root.join("src/Configuration.xml");
    fs::write(&config, fs::read_to_string(&config).unwrap().replace("</ChildObjects>", "<AccountingRegister>Ledger</AccountingRegister><ChartOfAccounts>Accounts</ChartOfAccounts></ChildObjects>")).unwrap();
    fs::create_dir_all(root.join("src/AccountingRegisters")).unwrap();
    fs::create_dir_all(root.join("src/ChartsOfAccounts")).unwrap();
    fs::write(root.join("src/ChartsOfAccounts/Accounts.xml"), "<MetaDataObject xmlns='http://v8.1c.ru/8.3/MDClasses'><ChartOfAccounts uuid='44444444-4444-4444-4444-444444444444'><Properties><Name>Accounts</Name><MaxExtDimensionCount>3</MaxExtDimensionCount></Properties></ChartOfAccounts></MetaDataObject>").unwrap();
    fs::write(root.join("src/AccountingRegisters/Ledger.xml"), "<MetaDataObject xmlns='http://v8.1c.ru/8.3/MDClasses'><AccountingRegister uuid='55555555-5555-5555-5555-555555555555'><Properties><Name>Ledger</Name><Correspondence>true</Correspondence><ChartOfAccounts>ChartOfAccounts.Accounts</ChartOfAccounts></Properties></AccountingRegister></MetaDataObject>").unwrap();
    fs::write(extension.join("src/AccountingRegisters/Ledger.xml"), "<MetaDataObject xmlns='http://v8.1c.ru/8.3/MDClasses'><AccountingRegister uuid='55555555-5555-5555-5555-555555555555'><Properties><Name>Ledger</Name><ObjectBelonging>Adopted</ObjectBelonging></Properties><ChildObjects><Resource uuid='66666666-6666-6666-6666-666666666666'><Properties><Name>Quantity</Name><Balance>false</Balance></Properties></Resource></ChildObjects></AccountingRegister></MetaDataObject>").unwrap();
    let mut expected = None;
    for locale in ["ru-RU", "en-US"] {
        let mut client = Client::new(&root, locale);
        let binding = source_connect_version(&mut client, &root, &private.join(locale), locale, 23);
        let state = open_source(&mut client, &binding, XML, false);
        let opened = client.request(
            "query/constructorOpen",
            &source_args(
                &binding,
                json!({"querySessionId":state["querySessionId"],"revision":state["revision"]}),
            ),
        );
        let page = client.request("query/constructorCatalog", &constructor_args(&binding, &opened, json!({"query":{"table":"AccountingRegister.Ledger.RecordsWithExtDimensions","virtualTables":true}})));
        let catalog = &page["catalog"];
        assert_eq!(catalog["found"], true);
        assert!(
            catalog["fields"]
                .as_array()
                .unwrap()
                .iter()
                .any(|f| f["english"] == "QuantityDr")
        );
        assert!(
            catalog["fields"]
                .as_array()
                .unwrap()
                .iter()
                .any(|f| f["english"] == "ExtDimensionDr3")
        );
        if let Some(expected) = &expected {
            assert_eq!(catalog, expected);
        } else {
            expected = Some(catalog.clone());
        }
        client.finish();
    }
    assert_eq!(
        fs::read_to_string(root.join("src").join(SOURCE)).unwrap(),
        XML
    );
}

/// The targeted root-kind path preserves case-folded bilingual lookup, boundaries and nested descriptors.
#[test]
fn catalog_table_lookup_keeps_exact_root_kind_and_dotted_suffixes() {
    let (_directory, root, private) = source_fixture();
    let src = root.join("src");
    let config = src.join("Configuration.xml");
    fs::write(
        &config,
        fs::read_to_string(&config).unwrap().replace(
            "</ChildObjects>",
            "<Catalog>Item</Catalog><Catalog>Items</Catalog><Document>Items</Document></ChildObjects>",
        ),
    ).unwrap();
    fs::create_dir_all(src.join("Catalogs")).unwrap();
    fs::create_dir_all(src.join("Documents")).unwrap();
    fs::write(src.join("Catalogs/Item.xml"), "<MetaDataObject xmlns='http://v8.1c.ru/8.3/MDClasses'><Catalog uuid='33333333-3333-3333-3333-333333333333'><Properties><Name>Item</Name></Properties><ChildObjects><Attribute uuid='44444444-4444-4444-4444-444444444444'><Properties><Name>OtherMarker</Name></Properties></Attribute></ChildObjects></Catalog></MetaDataObject>").unwrap();
    fs::write(src.join("Catalogs/Items.xml"), "<MetaDataObject xmlns='http://v8.1c.ru/8.3/MDClasses'><Catalog uuid='55555555-5555-5555-5555-555555555555'><Properties><Name>Items</Name></Properties><ChildObjects><Attribute uuid='66666666-6666-6666-6666-666666666666'><Properties><Name>CatalogMarker</Name></Properties></Attribute><TabularSection uuid='77777777-7777-7777-7777-777777777777'><Properties><Name>Rows</Name></Properties><ChildObjects><Attribute uuid='88888888-8888-8888-8888-888888888888'><Properties><Name>Quantity</Name></Properties></Attribute></ChildObjects></TabularSection></ChildObjects></Catalog></MetaDataObject>").unwrap();
    fs::write(src.join("Documents/Items.xml"), "<MetaDataObject xmlns='http://v8.1c.ru/8.3/MDClasses'><Document uuid='99999999-9999-9999-9999-999999999999'><Properties><Name>Items</Name></Properties><ChildObjects><Attribute uuid='aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa'><Properties><Name>DocumentMarker</Name></Properties></Attribute></ChildObjects></Document></MetaDataObject>").unwrap();
    let mut client = Client::new(&root, "en-US");
    let binding = source_connect_version(&mut client, &root, &private, "en-US", 32);
    let state = open_source(&mut client, &binding, XML, false);
    let opened = client.request(
        "query/constructorOpen",
        &source_args(
            &binding,
            json!({"querySessionId":state["querySessionId"],"revision":state["revision"]}),
        ),
    );
    let mut catalog = |table: &str| {
        client.request(
            "query/constructorCatalog",
            &constructor_args(
                &binding,
                &opened,
                json!({"query":{"table":table,"virtualTables":true}}),
            ),
        )["catalog"]
            .clone()
    };
    let item = catalog("Catalog.Items");
    assert_eq!(item, catalog("сПравочник.iTeMs"));
    let has = |page: &Value, value: &str| {
        page["fields"]
            .as_array()
            .unwrap()
            .iter()
            .any(|field| field["english"] == value)
    };
    assert!(has(&item, "CatalogMarker"));
    assert!(!has(&item, "OtherMarker") && !has(&item, "DocumentMarker"));
    assert!(has(&catalog("Document.Items"), "DocumentMarker"));
    assert!(has(&catalog("Catalog.Items.Rows"), "Quantity"));
    let missing = catalog("Catalog.ItemsExtra");
    assert_eq!(missing["found"], false);
    assert_eq!(missing["fields"], json!([]));
    client.finish();
}

/// Declared synonyms are optional, localized, and do not become query identifiers.
#[test]
fn catalog_field_synonyms_are_opt_in_and_keep_qualified_identity() {
    let (_directory, root, private) = source_fixture();
    let src = root.join("src");
    let config = src.join("Configuration.xml");
    fs::write(
        &config,
        fs::read_to_string(&config)
            .unwrap()
            .replace("</ChildObjects>", "<Catalog>Items</Catalog></ChildObjects>"),
    )
    .unwrap();
    fs::create_dir_all(src.join("Catalogs")).unwrap();
    fs::write(src.join("Catalogs/Items.xml"), r#"<MetaDataObject xmlns="http://v8.1c.ru/8.3/MDClasses" xmlns:v8="http://v8.1c.ru/8.1/data/core"><Catalog uuid="33333333-3333-3333-3333-333333333333"><Properties><Name>Items</Name></Properties><ChildObjects>
      <Attribute uuid="44444444-4444-4444-4444-444444444444"><Properties><Name>GrossWeight</Name><Synonym><v8:item><v8:lang>ru</v8:lang><v8:content>Фактический вес</v8:content></v8:item><v8:item><v8:lang>en</v8:lang><v8:content>Gross mass</v8:content></v8:item></Synonym></Properties></Attribute>
      <Attribute uuid="55555555-5555-5555-5555-555555555555"><Properties><Name>NetWeight</Name><Synonym><v8:item><v8:lang>ru</v8:lang><v8:content>Фактический вес</v8:content></v8:item></Synonym></Properties></Attribute>
      <Attribute uuid="66666666-6666-6666-6666-666666666666"><Properties><Name>NoLabel</Name></Properties></Attribute>
    </ChildObjects></Catalog></MetaDataObject>"#).unwrap();
    let qualifier = "ДлинныйПсевдонимТоваров";
    let mut legacy = None;
    for minor in [159, 160] {
        let mut client = Client::new(&root, "en-US");
        let binding = source_connect_version(
            &mut client,
            &root,
            &private.join(minor.to_string()),
            "en-US",
            minor,
        );
        let state = open_source(&mut client, &binding, XML, false);
        let opened = client.request(
            "query/constructorOpen",
            &source_args(
                &binding,
                json!({"querySessionId":state["querySessionId"],"revision":state["revision"]}),
            ),
        );
        let normal = client.request(
            "query/constructorCatalog",
            &constructor_args(
                &binding,
                &opened,
                json!({"query":{"table":"Catalog.Items","qualifier":qualifier}}),
            ),
        )["catalog"]["fields"]
            .clone();
        assert!(
            normal
                .as_array()
                .unwrap()
                .iter()
                .all(|f| f.get("synonyms").is_none())
        );
        if minor == 159 {
            legacy = Some(normal);
            assert!(client.response("query/constructorCatalog", &constructor_args(&binding, &opened, json!({"query":{"table":"Catalog.Items","qualifier":qualifier,"fieldSynonyms":true}}))).get("error").is_some());
        } else {
            assert_eq!(Some(normal.clone()), legacy);
            let with = client.request("query/constructorCatalog", &constructor_args(&binding, &opened, json!({"query":{"table":"Catalog.Items","qualifier":qualifier,"fieldSynonyms":true}})))["catalog"]["fields"].clone();
            let field_name = |name: &str| format!("{qualifier}.{name}");
            let fields = with.as_array().unwrap();
            let gross = fields
                .iter()
                .find(|f| f["english"] == field_name("GrossWeight"))
                .unwrap();
            let net = fields
                .iter()
                .find(|f| f["english"] == field_name("NetWeight"))
                .unwrap();
            let no_label = fields
                .iter()
                .find(|f| f["english"] == field_name("NoLabel"))
                .unwrap();
            assert_eq!(
                gross["synonyms"],
                json!([{"language":"ru","content":"Фактический вес"},{"language":"en","content":"Gross mass"}])
            );
            assert_eq!(
                net["synonyms"],
                json!([{"language":"ru","content":"Фактический вес"}])
            );
            assert!(no_label.get("synonyms").is_none());
            let stripped = fields
                .iter()
                .cloned()
                .map(|mut f| {
                    f.as_object_mut().unwrap().remove("synonyms");
                    f
                })
                .collect::<Vec<_>>();
            assert_eq!(json!(stripped), normal);
        }
        client.finish();
    }
}

/// Total sections and result projections share the same private draft and negotiated compatibility boundary.
#[test]
fn totals_rpc_is_localized_private_and_unavailable_to_older_clients() {
    for locale in ["en-US", "ru-RU"] {
        for minor in [22, 23] {
            let (_directory, root, private) = source_fixture();
            let mut client = Client::new(&root, locale);
            let binding = source_connect_version(&mut client, &root, &private, locale, minor);
            let state = open_source(&mut client, &binding, XML, false);
            let draft = if locale == "ru-RU" {
                "ВЫБРАТЬ 1 КАК Value"
            } else {
                "SELECT 1 AS Value"
            };
            let state = source_draft(&mut client, &binding, &state, draft);
            let opened = client.request(
                "query/constructorOpen",
                &source_args(
                    &binding,
                    json!({"querySessionId":state["querySessionId"],"revision":state["revision"]}),
                ),
            );
            let action = constructor_args(
                &binding,
                &opened,
                json!({"action":{"kind":"compose","statement":0,"selection":null,
                "expression":{"kind":"totalField","expression":"Value","alias":"","aggregate":"sum"}}}),
            );
            if minor < 23 {
                assert_eq!(
                    client.response("query/constructorAction", &action)["error"]["code"],
                    -32601
                );
                continue;
            }
            let changed = client.request("query/constructorAction", &action);
            let model = &changed["constructor"];
            assert!(
                model["text"]
                    .as_str()
                    .unwrap()
                    .contains(if locale == "ru-RU" {
                        "ИТОГИ"
                    } else {
                        "TOTALS"
                    })
            );
            assert_eq!(
                model["statements"][0]["append"].as_array().unwrap().len(),
                8
            );
            assert_eq!(
                model["statements"][0]["clauses"][2]["items"][0]["visual"]["kind"],
                "overall"
            );
            let projection = client.request(
                "query/constructorCatalog",
                &constructor_args(&binding, &changed, json!({"query":{"scope":0}})),
            );
            assert_eq!(projection["catalog"]["fields"][0]["english"], "Value");
            let cleared = client.request("query/constructorAction", &constructor_args(&binding, &changed,
                json!({"action":{"kind":"remove","selection":{"statement":0,"clause":2,"item":0}}})));
            assert_eq!(
                cleared["constructor"]["statements"][0]["clauses"]
                    .as_array()
                    .unwrap()
                    .len(),
                1
            );
            assert_eq!(source_parts(&mut client, &binding, &cleared)[3], draft);
            assert_eq!(
                fs::read_to_string(root.join("src").join(SOURCE)).unwrap(),
                XML
            );
        }
    }
}

/// Every scope and source selector belongs to one revision; nested and UNION editing remain private until explicit finish.
#[test]
fn nested_and_union_rpc_share_revision_bound_sources_and_aligned_columns() {
    for locale in ["en-US", "ru-RU"] {
        let (_directory, root, private) = source_fixture();
        let mut client = Client::new(&root, locale);
        let binding = source_connect_version(&mut client, &root, &private, locale, 23);
        let state = open_source(&mut client, &binding, XML, false);
        let opened = client.request(
            "query/constructorOpen",
            &source_args(
                &binding,
                json!({"querySessionId":state["querySessionId"],"revision":state["revision"]}),
            ),
        );
        let nested = client.request("query/constructorAction", &constructor_args(&binding, &opened,
            json!({"action":{"kind":"compose","statement":0,"selection":null,"expression":{"kind":"subquerySource","alias":"Q"}}})));
        assert_eq!(nested["constructor"]["scopes"].as_array().unwrap().len(), 2);
        let fields = client.request(
            "query/constructorCatalog",
            &constructor_args(
                &binding,
                &nested,
                json!({"query":{"source":{"statement":0,"clause":1,"item":0},"qualifier":"Q"}}),
            ),
        );
        assert_eq!(fields["catalog"]["fields"][0]["english"], "Q.Value");
        let selected = client.request("query/constructorAction", &constructor_args(&binding, &nested,
            json!({"action":{"kind":"compose","statement":0,"selection":null,"expression":{"kind":"field","expression":"Q.Value","alias":"Bound","aggregate":null}}})));
        let renamed = client.request("query/constructorAction", &constructor_args(&binding, &selected,
            json!({"action":{"kind":"replace","selection":{"statement":1,"clause":0,"item":0},"text":"1 AS Updated"}})));
        assert!(
            renamed["constructor"]["text"]
                .as_str()
                .unwrap()
                .contains("Q.Updated AS Bound")
        );
        let union = client.request(
            "query/constructorAction",
            &constructor_args(
                &binding,
                &renamed,
                json!({"action":{"kind":"addUnion","statement":1,"all":true}}),
            ),
        );
        assert_eq!(union["constructor"]["scopes"][1]["branches"], json!([1, 2]));
        let changed = client.request("query/constructorAction", &constructor_args(&binding, &union,
            json!({"action":{"kind":"compose","statement":2,"selection":null,"expression":{"kind":"field","expression":"9","alias":"Extra","aggregate":null}}})));
        assert!(
            changed["constructor"]["text"]
                .as_str()
                .unwrap()
                .contains("NULL AS Extra")
        );
        assert_eq!(changed["constructor"]["issues"], json!([]));
        assert_eq!(source_parts(&mut client, &binding, &changed)[3], "SELECT 1");
        assert_eq!(
            fs::read_to_string(root.join("src").join(SOURCE)).unwrap(),
            XML
        );
    }
}

/// Virtual-table calls are portable structured actions; older clients retain their previous bounded contract.
#[test]
fn virtual_table_rpc_is_negotiated_and_never_mutates_the_canonical_draft() {
    for locale in ["en-US", "ru-RU"] {
        for minor in [22, 23] {
            let (_directory, root, private) = source_fixture();
            let config = root.join("src/Configuration.xml");
            fs::write(&config, fs::read_to_string(&config).unwrap().replace("<CommonForm>Queries</CommonForm>", "<CommonForm>Queries</CommonForm><AccumulationRegister>Stock</AccumulationRegister>")).unwrap();
            fs::create_dir(root.join("src/AccumulationRegisters")).unwrap();
            fs::write(root.join("src/AccumulationRegisters/Stock.xml"), "<MetaDataObject xmlns='http://v8.1c.ru/8.3/MDClasses'><AccumulationRegister uuid='33333333-3333-3333-3333-333333333333'><Properties><Name>Stock</Name><RegisterType>Balance</RegisterType></Properties><ChildObjects/></AccumulationRegister></MetaDataObject>").unwrap();
            let mut client = Client::new(&root, locale);
            let binding = source_connect_version(&mut client, &root, &private, locale, minor);
            let state = open_source(&mut client, &binding, XML, false);
            let opened = client.request(
                "query/constructorOpen",
                &source_args(
                    &binding,
                    json!({"querySessionId":state["querySessionId"],"revision":state["revision"]}),
                ),
            );
            let query = constructor_args(
                &binding,
                &opened,
                json!({"query":{"virtualTables":true,"table":"AccumulationRegister.Stock.Balance"}}),
            );
            let action = constructor_args(
                &binding,
                &opened,
                json!({"action":{"kind":"compose","statement":0,"selection":null,"expression":{"kind":"virtualSource","table":"AccumulationRegister.Stock.Balance","alias":"S","parameters":["","Item = &Item"]}}}),
            );
            if minor < 23 {
                assert_eq!(
                    client.response("query/constructorCatalog", &query)["error"]["code"],
                    -32601
                );
                assert_eq!(
                    client.response("query/constructorAction", &action)["error"]["code"],
                    -32601
                );
            } else {
                let page = client.request("query/constructorCatalog", &query);
                assert_eq!(page["catalog"]["parameters"][0]["key"], "period");
                assert_eq!(page["catalog"]["parameters"][1]["key"], "condition");
                let changed = client.request("query/constructorAction", &action);
                assert!(
                    changed["constructor"]["text"]
                        .as_str()
                        .unwrap()
                        .contains("Balance(, Item = &Item) AS S")
                );
                assert_eq!(
                    changed["constructor"]["statements"][0]["clauses"][1]["items"][0]["visual"]["kind"],
                    "virtualSource"
                );
                assert_eq!(source_parts(&mut client, &binding, &changed)[3], "SELECT 1");
            }
            assert_eq!(
                fs::read_to_string(root.join("src").join(SOURCE)).unwrap(),
                XML
            );
        }
    }
}

/// Source aliases must not change a dynamic list's explicit or implicit SELECT fields.
#[test]
fn virtual_source_and_join_keep_the_dynamic_list_projection() {
    let draft = "ВЫБРАТЬ Т.Код КАК Code, Т.Наименование ИЗ Справочник.Товары КАК Т";
    let table = "РегистрСведений.ОчередьОбменаДокументами.СрезПоследних";
    let alias = "ОчередьОбменаДокументамиСрезПоследних";
    let period = "КОНЕЦПЕРИОДА(ДОБАВИТЬКДАТЕ(&Дата, ДЕНЬ, 1), ДЕНЬ)";
    for locale in ["ru-RU", "en-US"] {
        let (_directory, root, private) = source_fixture();
        let mut client = Client::new(&root, locale);
        let binding = source_connect_version(&mut client, &root, &private, locale, 32);
        let owner = XML.replace("SELECT 1", draft);
        let state = open_source(&mut client, &binding, &owner, false);
        let opened = client.request(
            "query/constructorOpen",
            &source_args(
                &binding,
                json!({"querySessionId":state["querySessionId"],"revision":state["revision"]}),
            ),
        );
        let before = &opened["constructor"]["statements"][0];
        assert_eq!(opened["constructor"]["text"], draft);
        for (expression, expected) in [
            (
                json!({"kind":"virtualSource","table":table,"alias":"","parameters":[period]}),
                format!("{draft},\n{table}({period}) КАК {alias}"),
            ),
            (
                json!({"kind":"virtualJoin","table":table,"alias":"","parameters":[period],
                    "join":"left","left":"Т.Ссылка","comparison":"equal","right":"Товар"}),
                format!(
                    "{draft}\nЛЕВОЕ СОЕДИНЕНИЕ {table}({period}) КАК {alias} ПО Т.Ссылка = {alias}.Товар\n"
                ),
            ),
        ] {
            let args = constructor_args(
                &binding,
                &opened,
                json!({"action":{"kind":"compose","statement":0,"selection":null,"expression":expression}}),
            );
            let result = client.request("query/constructorPreview", &args);
            let after = &result["preview"]["statements"][0];
            assert_eq!(result["preview"]["text"], expected);
            assert_eq!(after["columns"], before["columns"]);
            assert_eq!(after["clauses"][0], before["clauses"][0]);
            assert_eq!(after["sources"][0], before["sources"][0]);
            assert_eq!(after["sources"][1]["alias"], alias);
            assert_eq!(after["sources"][1]["table"], table);
            assert_eq!(after["sources"][1]["parameters"], json!([period]));
        }
        client.finish();
    }
}

/// Catalog reads and typed operations use one constructor identity and cannot advance the canonical draft before Finish.
#[test]
fn visual_constructor_rpc_binds_catalog_and_operations_to_the_same_revision_and_application() {
    for locale in ["en-US", "ru-RU"] {
        let (_directory, root, private) = source_fixture();
        let config = root.join("src/Configuration.xml");
        fs::write(
            &config,
            fs::read_to_string(&config).unwrap().replace(
                "<CommonForm>Queries</CommonForm>",
                "<CommonForm>Queries</CommonForm><Catalog>Items</Catalog>",
            ),
        )
        .unwrap();
        fs::create_dir(root.join("src/Catalogs")).unwrap();
        fs::write(root.join("src/Catalogs/Items.xml"), "<MetaDataObject xmlns='http://v8.1c.ru/8.3/MDClasses'><Catalog uuid='33333333-3333-3333-3333-333333333333'><Properties><Name>Items</Name></Properties><ChildObjects><Attribute uuid='44444444-4444-4444-4444-444444444444'><Properties><Name>Article</Name></Properties></Attribute></ChildObjects></Catalog></MetaDataObject>").unwrap();
        let mut client = Client::new(&root, locale);
        let mut binding = source_connect_version(&mut client, &root, &private, locale, 22);
        let state = open_source(&mut client, &binding, XML, false);
        let opened = client.request(
            "query/constructorOpen",
            &source_args(
                &binding,
                json!({"querySessionId":state["querySessionId"],"revision":state["revision"]}),
            ),
        );
        let catalog = client.request(
            "query/constructorCatalog",
            &constructor_args(&binding, &opened, json!({"query":{"search":"Items"}})),
        );
        assert_eq!(catalog["catalog"]["tables"][0]["english"], "Catalog.Items");
        let fields = client.request(
            "query/constructorCatalog",
            &constructor_args(
                &binding,
                &opened,
                json!({"query":{"table":"Catalog.Items","qualifier":"I"}}),
            ),
        );
        assert!(
            fields["catalog"]["fields"]
                .as_array()
                .unwrap()
                .iter()
                .any(|field| field["english"] == "I.Article")
        );
        let descriptor = root.join("src/Catalogs/Items.xml");
        fs::write(
            &descriptor,
            fs::read_to_string(&descriptor)
                .unwrap()
                .replace("<Name>Article</Name>", "<Name>Sku</Name>"),
        )
        .unwrap();
        let request = json!({"query":{"table":"Catalog.Items","qualifier":"I"}});
        let previous_generation = constructor_args(&binding, &opened, request.clone());
        let refreshed = client.request(
            "metadata/refresh",
            &source_args(
                &binding,
                json!({"node":{"kind":"object","objectId":"catalog:Items"}}),
            ),
        );
        assert_ne!(refreshed["generation"], binding["generation"]);
        assert_eq!(
            client.response("query/constructorCatalog", &previous_generation)["error"]["data"]["kind"],
            "stale_generation"
        );
        binding["generation"] = refreshed["generation"].clone();
        let fields = client.request(
            "query/constructorCatalog",
            &constructor_args(&binding, &opened, request),
        );
        let fields = fields["catalog"]["fields"].as_array().unwrap();
        assert!(fields.iter().any(|field| field["english"] == "I.Sku"));
        assert!(!fields.iter().any(|field| field["english"] == "I.Article"));
        let changed = client.request("query/constructorAction", &constructor_args(&binding, &opened,
            json!({"action":{"kind":"compose","statement":0,"selection":null,"expression":{"kind":"source","table":"Catalog.Items","alias":"I"}}})));
        assert!(
            changed["constructor"]["text"]
                .as_str()
                .unwrap()
                .contains("FROM Catalog.Items AS I")
        );
        assert_eq!(source_parts(&mut client, &binding, &changed)[3], "SELECT 1");
        let rejected = client.response(
            "query/constructorCatalog",
            &constructor_args(&binding, &opened, json!({"query":{}})),
        );
        assert_eq!(
            rejected["error"]["data"]["details"]["reason"],
            "stale_draft"
        );
        assert_eq!(
            fs::read_to_string(root.join("src").join(SOURCE)).unwrap(),
            XML
        );
    }
}

/// Constructor identities are copied from replies; the client never implements parsing or source generation.
fn constructor_args(binding: &Value, state: &Value, extra: Value) -> Value {
    let mut value = source_args(
        binding,
        json!({"querySessionId":state["querySessionId"],
        "constructorId":state["constructor"]["id"],"constructorRevision":state["constructor"]["revision"]}),
    );
    let Value::Object(fields) = extra else {
        panic!("fixture extras")
    };
    value.as_object_mut().unwrap().extend(fields);
    value
}

/// A real generic recovery upload cannot bypass the canonical draft's exclusive constructor lock.
fn check_competing_checkpoint(client: &mut Client, binding: &Value, state: &Value) {
    let mut parts = source_parts(client, binding, state);
    parts[3] = "SELECT competing input".into();
    let upload = begin(
        client,
        binding,
        &parts,
        state["record"]["revision"].as_str(),
    );
    append_parts(client, binding, &upload, &parts);
    let result = client.response(
        "query/recoveryCommit",
        &args(binding, json!({"updateId":upload["updateId"]})),
    );
    assert_eq!(
        result["error"]["data"]["details"]["reason"],
        "constructor_busy"
    );
    let result = client.response(
        "query/recoveryRemove",
        &args(
            binding,
            json!({"id":ID,"revision":state["record"]["revision"]}),
        ),
    );
    assert_eq!(
        result["error"]["data"]["details"]["reason"],
        "constructor_busy"
    );
}

/// Model/actions/finish use the same journal and draft in either locale, while XML and its disk bytes remain untouched.
#[test]
fn constructor_rpc_owns_the_canonical_draft_and_publishes_only_on_explicit_finish() {
    for locale in ["en-US", "ru-RU"] {
        let (_directory, root, private) = source_fixture();
        let mut client = Client::new(&root, locale);
        let binding = source_connect_version(&mut client, &root, &private, locale, 21);
        let state = open_source(&mut client, &binding, XML, false);
        let state = source_draft(&mut client, &binding, &state, DRAFT);
        let opened = client.request(
            "query/constructorOpen",
            &source_args(
                &binding,
                json!({"querySessionId":state["querySessionId"],"revision":state["revision"]}),
            ),
        );
        assert_eq!(opened["constructorActive"], true);
        assert_eq!(opened["draftWritable"], false);
        assert_eq!(opened["constructor"]["text"], DRAFT);
        assert_eq!(
            opened["constructor"]["statements"][1]["unavailable"],
            "unsupported_statement"
        );
        check_competing_checkpoint(&mut client, &binding, &opened);
        let changed = client.request(
            "query/constructorAction",
            &constructor_args(
                &binding,
                &opened,
                json!({"action":{"kind":"append","statement":0,"clause":"fields","text":"C"}}),
            ),
        );
        let text = changed["constructor"]["text"].as_str().unwrap();
        assert!(text.ends_with(";\nDROP Temp"));
        assert!(text.contains("// keep 😀"));
        assert_eq!(source_parts(&mut client, &binding, &changed)[3], DRAFT);
        assert_eq!(changed["record"]["revision"], state["record"]["revision"]);
        let refused = client.response(
            "query/constructorFinish",
            &constructor_args(
                &binding,
                &changed,
                json!({"nativeSnapshot":snapshot("late native input")}),
            ),
        );
        assert_eq!(refused["error"]["data"]["details"]["reason"], "stale_draft");
        let staged = client.request(
            "query/constructorPlan",
            &constructor_args(
                &binding,
                &changed,
                json!({"nativeSnapshot":snapshot(DRAFT)}),
            ),
        );
        assert_eq!(staged["constructorActive"], true);
        assert_eq!(source_parts(&mut client, &binding, &staged)[3], DRAFT);
        assert_eq!(applied_text(DRAFT, &staged["draftPlan"]), text);
        let refused=client.response("query/constructorFinish",&constructor_args(&binding,&changed,json!({"nativeSnapshot":snapshot(DRAFT),"resultSnapshot":snapshot("different native result")})));
        assert_eq!(refused["error"]["data"]["details"]["reason"], "stale_draft");
        let finished = client.request(
            "query/constructorFinish",
            &constructor_args(
                &binding,
                &changed,
                json!({"nativeSnapshot":snapshot(DRAFT)}),
            ),
        );
        assert_eq!(finished["constructorActive"], false);
        assert_eq!(finished["draftWritable"], true);
        assert_eq!(applied_text(DRAFT, &finished["draftPlan"]), text);
        assert_eq!(source_parts(&mut client, &binding, &finished)[3], text);
        assert_eq!(finished["applyPending"], false);
        assert_eq!(
            fs::read_to_string(root.join("src").join(SOURCE)).unwrap(),
            XML
        );
        let reopened = client.request("query/constructorOpen", &source_args(&binding, json!({"querySessionId":finished["querySessionId"],"revision":finished["revision"]})));
        let changed = client.request(
            "query/constructorAction",
            &constructor_args(
                &binding,
                &reopened,
                json!({"action":{"kind":"append","statement":0,"clause":"order","text":"C"}}),
            ),
        );
        let cancelled = client.request(
            "query/constructorCancel",
            &constructor_args(&binding, &changed, json!({})),
        );
        assert_eq!(cancelled["released"], true);
        assert_eq!(source_parts(&mut client, &binding, &cancelled)[3], text);
        assert_eq!(
            cancelled["record"]["revision"],
            finished["record"]["revision"]
        );
    }
}

/// Destructive comment disposition and read-only rights are core decisions, not a native UI convention.
#[test]
fn constructor_rpc_requires_comment_decision_and_preserves_read_only() {
    let (_directory, root, private) = source_fixture();
    let mut client = Client::new(&root, "en-US");
    let binding = source_connect_version(&mut client, &root, &private, "en-US", 21);
    let state = open_source(&mut client, &binding, XML, false);
    let state = source_draft(&mut client, &binding, &state, DRAFT);
    let opened = client.request(
        "query/constructorOpen",
        &source_args(
            &binding,
            json!({"querySessionId":state["querySessionId"],"revision":state["revision"]}),
        ),
    );
    let action = json!({"kind":"remove","selection":{"statement":0,"clause":0,"item":1}});
    let refused = client.response(
        "query/constructorAction",
        &constructor_args(&binding, &opened, json!({"action":action})),
    );
    assert_eq!(
        refused["error"]["data"]["details"]["reason"],
        "constructor_comments_require_decision"
    );
    let mut action = action;
    action["comments"] = json!("keep");
    let kept = client.request(
        "query/constructorAction",
        &constructor_args(&binding, &opened, json!({"action":action})),
    );
    assert!(
        kept["constructor"]["text"]
            .as_str()
            .unwrap()
            .contains("// keep 😀")
    );
    client.request(
        "query/constructorCancel",
        &constructor_args(&binding, &kept, json!({})),
    );
    client.request(
        "query/sessionClose",
        &source_args(&binding, json!({"querySessionId":state["querySessionId"]})),
    );
    client.request(
        "query/recoveryRemove",
        &args(
            &binding,
            json!({"id":ID,"revision":state["record"]["revision"]}),
        ),
    );
    let readonly = open_source(&mut client, &binding, XML, true);
    let readonly = client.request(
        "query/constructorOpen",
        &source_args(
            &binding,
            json!({"querySessionId":readonly["querySessionId"],"revision":readonly["revision"]}),
        ),
    );
    assert_eq!(readonly["constructor"]["writable"], false);
    let rejected = client.response(
        "query/constructorAction",
        &constructor_args(
            &binding,
            &readonly,
            json!({"action":{"kind":"append","statement":0,"clause":"fields","text":"2"}}),
        ),
    );
    assert_eq!(
        rejected["error"]["data"]["details"]["reason"],
        "user_read_only"
    );
    let finished = client.request(
        "query/constructorFinish",
        &constructor_args(
            &binding,
            &readonly,
            json!({"nativeSnapshot":snapshot("SELECT 1")}),
        ),
    );
    assert_eq!(finished["draftPlan"]["noOp"], true);
    assert_eq!(finished["draftWritable"], false);
}

/// Negotiated 1.20 clients retain projection/editing support without access to the new exclusive-constructor lifecycle.
#[test]
fn constructor_rpc_requires_api_121() {
    let (_directory, root, private) = source_fixture();
    let mut client = Client::new(&root, "en-US");
    source_connect_version(&mut client, &root, &private, "en-US", 20);
    let refused = client.response("query/constructorOpen", &json!({}));
    assert_eq!(refused["error"]["code"], -32601);
}

/// Source-comment placement is explicit and maps a native UTF-16 cursor through ESKA, including supplementary characters.
#[test]
fn source_comment_rpc_maps_destinations_and_requires_explicit_placement() {
    let (_directory, root, private) = source_fixture();
    let mut client = Client::new(&root, "ru-RU");
    let binding = source_connect_version(&mut client, &root, &private, "ru-RU", 21);
    let owner = XML.replace("SELECT 1", "SELECT Long<!--anchor-->Name");
    let draft = "SELECT \"😀\" AS A";
    let state = open_source(&mut client, &binding, &owner, false);
    let state = source_draft(&mut client, &binding, &state, draft);
    let comments = client.request("query/sessionComments", &source_args(&binding, json!({"querySessionId":state["querySessionId"],
        "revision":state["revision"],"positions":[{"line":0,"character":10},{"line":0,"character":9}]})));
    assert_eq!(comments["needsDecision"], true);
    assert_eq!(comments["snapshot"], snapshot(draft));
    assert_eq!(comments["comments"][0]["text"], "<!--anchor-->");
    assert_eq!(comments["positions"][0]["queryOffset"], 12);
    assert!(
        comments["positions"][1]["queryOffset"].is_null(),
        "surrogate interiors are not byte anchors"
    );
    let plan = client.request("query/sessionPrepare", &source_args(&binding, json!({"querySessionId":state["querySessionId"],"revision":state["revision"],
        "owner":native(7,&owner,true,false),"comments":[{"comment":0,"queryOffset":comments["positions"][0]["queryOffset"]}]})));
    assert!(applied_text(&owner, &plan["plan"]).contains("😀<!--anchor-->\" AS A"));
    assert_eq!(
        fs::read_to_string(root.join("src").join(SOURCE)).unwrap(),
        XML
    );
}

/// BSL source-only comments can be retained only before a continuation line, never inside its string token.
#[test]
fn source_comment_rpc_filters_unsafe_bsl_destinations() {
    let (_directory, root, private) = source_fixture();
    fs::write(
        root.join("src/Ext/ManagedApplicationModule.bsl"),
        "// disk fixture\n",
    )
    .unwrap();
    let mut client = Client::new(&root, "en-US");
    let binding = source_connect_version(&mut client, &root, &private, "en-US", 21);
    let state = projections::open(&mut client, &binding);
    let comments = client.request("query/sessionComments", &source_args(&binding, json!({"querySessionId":state["querySessionId"],
        "revision":state["revision"],"positions":[{"line":0,"character":0},{"line":0,"character":5},{"line":1,"character":0}]})));
    assert_eq!(comments["lineStartsOnly"], true);
    assert!(comments["positions"][0]["queryOffset"].is_null());
    assert!(comments["positions"][1]["queryOffset"].is_null());
    assert_eq!(
        comments["positions"][2]["queryOffset"],
        "SELECT Т.Ар\n".len()
    );
}

#[test]
fn parameter_navigation_is_negotiated_read_only_and_revision_bound() {
    let (_directory, root, private) = source_fixture();
    let text = "SELECT &Дата AS A, &дата AS B, \"😀 &ignored\" AS C; SELECT &Other AS D";
    for minor in [160, 161] {
        let mut client = Client::new(&root, "ru-RU");
        let binding = source_connect_version(
            &mut client,
            &root,
            &private.join(minor.to_string()),
            "ru-RU",
            minor,
        );
        let state = open_source(&mut client, &binding, XML, false);
        let state = source_draft(&mut client, &binding, &state, text);
        let opened = client.request(
            "query/constructorOpen",
            &source_args(
                &binding,
                json!({"querySessionId":state["querySessionId"],"revision":state["revision"]}),
            ),
        );
        let args = constructor_args(
            &binding,
            &opened,
            json!({"view":{"kind":"parameters","offset":0,"limit":128}}),
        );
        if minor == 160 {
            assert!(
                client
                    .response("query/constructorText", &args)
                    .get("error")
                    .is_some()
            );
        } else {
            let page = client.request("query/constructorText", &args);
            assert_eq!(
                page["parameters"]["names"],
                json!([{"name":"Other","count":1},{"name":"Дата","count":2}])
            );
            let hits = client.request(
                "query/constructorText",
                &constructor_args(
                    &binding,
                    &opened,
                    json!({"view":{"kind":"parameters","offset":0,"limit":128,"name":"ДАТА"}}),
                ),
            );
            assert_eq!(hits["parameters"]["total"], 2);
            let occurrences = hits["parameters"]["occurrences"].as_array().unwrap();
            assert_eq!(occurrences.len(), 2);
            for hit in occurrences {
                let located = client.request(
                    "query/constructorLocate",
                    &constructor_args(
                        &binding,
                        &opened,
                        json!({"target":{"kind":"range","range":hit["range"]}}),
                    ),
                );
                assert_eq!(located["location"]["range"], hit["range"]);
                assert_eq!(located["location"]["utf16"], hit["utf16"]);
            }
            let mut outdated_request = args;
            outdated_request["constructorRevision"] = json!("0");
            assert!(
                client
                    .response("query/constructorText", &outdated_request)
                    .get("error")
                    .is_some()
            );
        }
        assert_eq!(source_parts(&mut client, &binding, &opened)[3], text);
        assert_eq!(
            fs::read_to_string(root.join("src").join(SOURCE)).unwrap(),
            XML
        );
        client.request(
            "query/constructorCancel",
            &constructor_args(&binding, &opened, json!({})),
        );
    }
}

#[test]
fn constructor_formatting_plan_reads_only_its_private_revision() {
    let (_directory, root, private) = source_fixture();
    let manifest = root.join("eska.toml");
    fs::write(
        &manifest,
        format!(
            "{}\n[format]\nexclude = [\"**/Form.xml\"]\n",
            fs::read_to_string(&manifest).unwrap()
        ),
    )
    .unwrap();
    let mut client = Client::new(&root, "en-US");
    let binding = source_connect_version(&mut client, &root, &private, "en-US", 162);
    let state = open_source(&mut client, &binding, XML, false);
    let opened = client.request(
        "query/constructorOpen",
        &source_args(
            &binding,
            json!({"querySessionId":state["querySessionId"],"revision":state["revision"]}),
        ),
    );
    let changed = client.request("query/constructorAction", &constructor_args(&binding, &opened,
        json!({"action":{"kind":"setText","text":"SELECT 2 AS LongAlias","editorNormalized":true}})));
    let request = constructor_args(
        &binding,
        &changed,
        json!({
            "revision":changed["constructor"]["revision"],
            "version":changed["constructor"]["revision"],
            "userReadOnly":false,
        }),
    );
    let plan = client.request("format/constructorQuery", &request);
    assert_eq!(plan["effective"]["excluded"], true);
    assert_eq!(
        plan["plan"]["source_sha256"],
        eska_project_core::formatting::protocol::source_sha256("SELECT 2 AS LongAlias")
    );
    assert_eq!(plan["plan"]["edits"], json!([]));
    let model = client.request(
        "query/constructorModel",
        &constructor_args(&binding, &changed, json!({})),
    );
    assert_eq!(model["constructor"], changed["constructor"]);
    let mut outdated_request = request.clone();
    outdated_request["revision"] = opened["constructor"]["revision"].clone();
    assert!(client.response("format/constructorQuery", &outdated_request)["error"].is_object());
    let mut supplied = request.clone();
    supplied["text"] = json!("SELECT 99");
    assert!(client.response("format/constructorQuery", &supplied)["error"].is_object());
    let mut read_only = request.clone();
    read_only["userReadOnly"] = json!(true);
    assert!(client.response("format/constructorQuery", &read_only)["error"].is_object());
    assert!(client.response("format/query", &request)["error"].is_object());
    client.request(
        "query/constructorCancel",
        &constructor_args(&binding, &changed, json!({})),
    );
    assert!(client.response("format/constructorQuery", &request)["error"].is_object());
    assert_eq!(
        fs::read_to_string(root.join("src").join(SOURCE)).unwrap(),
        XML
    );
    client.finish();
}

#[test]
fn constructor_formatting_is_negotiated_and_refuses_external_owner_changes() {
    let (_directory, root, private) = source_fixture();
    let manifest = root.join("eska.toml");
    fs::write(
        &manifest,
        format!(
            "{}\n[format]\nexclude = [\"**/Form.xml\"]\n",
            fs::read_to_string(&manifest).unwrap()
        ),
    )
    .unwrap();
    for minor in [161, 162] {
        let mut client = Client::new(&root, "en-US");
        let mut binding = source_connect_version(
            &mut client,
            &root,
            &private.join(minor.to_string()),
            "en-US",
            minor,
        );
        let state = open_source(&mut client, &binding, XML, false);
        let opened = client.request(
            "query/constructorOpen",
            &source_args(
                &binding,
                json!({"querySessionId":state["querySessionId"],"revision":state["revision"]}),
            ),
        );
        let request = constructor_args(
            &binding,
            &opened,
            json!({"revision":opened["constructor"]["revision"],"version":opened["constructor"]["revision"],"userReadOnly":false}),
        );
        if minor == 161 {
            assert!(client.response("format/constructorQuery", &request)["error"].is_object());
        } else {
            assert_eq!(
                client.request("format/constructorQuery", &request)["effective"]["excluded"],
                true
            );
            let path = root.join("src").join(SOURCE);
            let external = XML.replace("<other>keep</other>", "<other>external</other>");
            fs::write(&path, &external).unwrap();
            let refreshed = client.request(
                "metadata/refresh",
                &source_args(&binding, json!({"node":binding["node"]})),
            );
            binding["generation"] = refreshed["generation"].clone();
            let outdated_request = constructor_args(
                &binding,
                &opened,
                json!({"revision":opened["constructor"]["revision"],"version":opened["constructor"]["revision"],"userReadOnly":false}),
            );
            let rejected = client.response("format/constructorQuery", &outdated_request);
            assert_eq!(rejected["error"]["data"]["details"]["reason"], "conflict");
            assert_eq!(fs::read_to_string(path).unwrap(), external);
        }
        client.finish();
    }
}
