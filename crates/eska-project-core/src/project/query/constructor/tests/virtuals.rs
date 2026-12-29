use super::*;

#[test]
fn virtual_aliases_distinguish_registers_and_tables_within_one_statement() {
    let first = "SELECT 1 FROM T AS RatesSliceFirst;\n";
    let mut value = constructor(&format!("{first}SELECT 2"));
    for (table, alias) in [
        ("InformationRegister.Rates.SliceLast", "ratesslicelast"),
        ("InformationRegister.Prices.SliceLast", ""),
        ("InformationRegister.Rates.SliceFirst", ""),
        ("InformationRegister.Rates.SliceLast", ""),
        ("InformationRegister.Rates.SliceLast", ""),
    ] {
        apply(
            &mut value,
            &Action::Compose {
                statement: 1,
                selection: None,
                expression: Expression::VirtualSource {
                    table: table.into(),
                    alias: alias.into(),
                    parameters: vec![],
                },
            },
        );
    }
    assert!(value.text().starts_with(first));
    let sources = value.model().statements[1].source_bindings(value.text());
    assert_eq!(
        sources.iter().map(|s| s.alias.as_str()).collect::<Vec<_>>(),
        [
            "ratesslicelast",
            "PricesSliceLast",
            "RatesSliceFirst",
            "RatesSliceLast2",
            "RatesSliceLast3",
        ]
    );
}

#[test]
fn only_recognized_virtual_paths_include_the_register_in_the_alias() {
    for (table, expected) in [
        ("AccumulationRegister.Stock.Balance", "StockBalance"),
        ("РегистрБухгалтерии.Учет.ОборотыДтКт()", "УчетОборотыДтКт"),
        ("CalculationRegister.Pay.baseWages", "PaybaseWages"),
        ("AccumulationRegister.Stock", "Stock"),
        ("Document.Invoice.Balance", "Balance"),
    ] {
        let mut value = constructor("SELECT 1");
        apply(
            &mut value,
            &Action::Compose {
                statement: 0,
                selection: None,
                expression: Expression::Source {
                    table: table.into(),
                    alias: String::new(),
                },
            },
        );
        assert_eq!(
            value.text(),
            format!("SELECT 1\nFROM {table} AS {expected}\n")
        );
    }
}

#[test]
fn invalid_virtual_paths_and_aliases_leave_the_constructor_unchanged() {
    let mut value = constructor("SELECT 1");
    for (table, alias) in [
        ("InformationRegister..SliceLast", ""),
        ("InformationRegister.1Rates.SliceLast", ""),
        ("InformationRegister.Bad-Name.SliceLast", ""),
        ("InformationRegister.Rates.More.SliceLast", ""),
        ("InformationRegister.Rates.Balance", ""),
        ("Catalog.Rates.SliceLast", ""),
        ("РегистрСведений.Курсы.СрезПоследних", "Курсы.Срез"),
        ("InformationRegister.Rates.SliceLast", "R WHERE 1"),
    ] {
        let action = Action::Compose {
            statement: 0,
            selection: None,
            expression: Expression::VirtualSource {
                table: table.into(),
                alias: alias.into(),
                parameters: vec![],
            },
        };
        assert_eq!(
            value.apply(1, &action).unwrap_err(),
            Error::InvalidExpression
        );
        assert_eq!(value.text(), "SELECT 1");
        assert_eq!(value.revision(), 1);
    }
}

/// Calculation base suffixes follow the same case-insensitive query spelling as ordinary virtual tables.
#[test]
fn calculation_base_names_are_case_insensitive() {
    use crate::project::query::virtual_tables::VirtualTable;
    for name in [
        "calculationregister.Main.baseWages",
        "РЕГИСТРРАСЧЕТА.Main.БАЗАWages",
    ] {
        assert!(matches!(
            VirtualTable::resolve(name),
            Some((_, VirtualTable::Base))
        ));
    }
}

/// Optional empty calls may omit parentheses in existing queries; unchanged forms keep those exact bytes.
#[test]
fn virtual_sources_without_parentheses_retain_parameter_controls_and_exact_text() {
    for original in [
        "SELECT R.QuantityBalance FROM AccumulationRegister.Stock.Balance AS R",
        "SELECT 1 FROM InformationRegister.Rates.SliceLast",
        "ВЫБРАТЬ Р.КоличествоОстаток ИЗ РегистрНакопления.Stock.Остатки КАК Р",
    ] {
        let mut value = constructor(original);
        let clause = &value.model().statements[0].clauses[1];
        let expression = clause.items[0].visual(value.text(), clause).unwrap();
        assert!(
            matches!(&expression, Expression::VirtualSource { parameters, .. } if parameters.is_empty())
        );
        assert_eq!(
            value.model().statements[0].source_bindings(value.text())[0].parameters,
            Some(vec![])
        );
        apply(
            &mut value,
            &Action::Compose {
                statement: 0,
                selection: Some(selection(1, 0)),
                expression,
            },
        );
        assert_eq!(value.text(), original);
    }
}

/// Missing optional positions and commas inside nested expressions remain separate positional values.
#[test]
fn virtual_arguments_are_structured_and_unchanged_forms_are_exact() {
    let original = "select R.QuantityBalance from AccumulationRegister.Stock.Balance( , Item IN (&A, &B)) as R // keep 😀\r\n";
    let mut value = constructor(original);
    let clause = &value.model().statements[0].clauses[1];
    let expression = clause.items[0].visual(value.text(), clause).unwrap();
    assert!(
        matches!(&expression, Expression::VirtualSource { parameters, .. } if parameters == &["", "Item IN (&A, &B)"])
    );
    apply(
        &mut value,
        &Action::Compose {
            statement: 0,
            selection: Some(selection(1, 0)),
            expression,
        },
    );
    assert_eq!(value.text(), original);
    let binding = &value.model().statements[0].source_bindings(value.text())[0];
    assert_eq!(binding.table, "AccumulationRegister.Stock.Balance");
    assert_eq!(binding.parameters.as_ref().unwrap()[0], "");
    apply(
        &mut value,
        &Action::Compose {
            statement: 0,
            selection: Some(selection(1, 0)),
            expression: Expression::VirtualSource {
                table: binding.table.clone(),
                alias: "S".into(),
                parameters: vec!["&Date".into(), "Item IN (&A, &B)".into()],
            },
        },
    );
    assert!(
        value
            .text()
            .contains("Balance(&Date, Item IN (&A, &B)) AS S")
    );
    assert!(value.text().contains("select S.QuantityBalance"));
    assert!(value.text().contains("// keep 😀\r\n"));
}

/// An argument cannot inject another positional value, source alias or package statement.
#[test]
fn virtual_argument_rejection_leaves_text_and_revision_unchanged() {
    let mut value = constructor("ВЫБРАТЬ 1");
    for parameters in [
        vec!["&A, &B"],
        vec!["&A); ВЫБРАТЬ 9"],
        vec!["// скрыть )"],
        vec!["1", "2", "3"],
    ] {
        let before = value.text().to_owned();
        let revision = value.revision();
        assert!(
            value
                .apply(
                    revision,
                    &Action::Compose {
                        statement: 0,
                        selection: None,
                        expression: Expression::VirtualSource {
                            table: "РегистрНакопления.Запасы.Остатки".into(),
                            alias: String::new(),
                            parameters: parameters.into_iter().map(str::to_owned).collect()
                        }
                    }
                )
                .is_err()
        );
        assert_eq!(value.text(), before);
        assert_eq!(value.revision(), revision);
    }
    apply(
        &mut value,
        &Action::Compose {
            statement: 0,
            selection: None,
            expression: Expression::VirtualSource {
                table: "РегистрНакопления.Запасы.Остатки".into(),
                alias: "О".into(),
                parameters: vec![String::new(), "Товар = &Товар".into()],
            },
        },
    );
    assert!(
        value
            .text()
            .contains("ИЗ РегистрНакопления.Запасы.Остатки(, Товар = &Товар) КАК О")
    );
}
