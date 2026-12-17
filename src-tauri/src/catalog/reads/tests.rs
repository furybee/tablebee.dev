use super::selection::{Filter, Operator, Sort};
use super::*;
use crate::catalog::Direction;

use crate::catalog::mutations::{apply_set, Change, Mutation, StagedChange};
use std::time::{SystemTime, UNIX_EPOCH};

async fn apply(options: Opts, table: TableRef, changes: Vec<Change>) -> Result<Mutation, Issue> {
    apply_set(
        options,
        changes
            .into_iter()
            .map(|change| StagedChange {
                table: table.clone(),
                change,
            })
            .collect(),
    )
    .await
}

#[tokio::test]
#[ignore = "requires a disposable MySQL server; see README"]
async fn browses_and_updates_a_table_with_an_exact_composite_key() {
    let options = Opts::from_url(&std::env::var("TABLEBEE_TEST_MYSQL_URL").unwrap()).unwrap();
    let mut connection = database::open(options.clone()).await.unwrap();
    let schema = connection
        .query_first::<String, _>("SELECT DATABASE()")
        .await
        .unwrap()
        .unwrap();
    let suffix = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_micros();
    let table = TableRef {
        schema,
        name: format!("tablebee_parity_{suffix}"),
    };
    let name = table.sql_name();
    connection.query_drop(format!(
        "CREATE TABLE {name} (id BIGINT UNSIGNED NOT NULL, part VARCHAR(20) NOT NULL, note TEXT NULL, \
         quantity DECIMAL(20,4) NOT NULL DEFAULT 0, PRIMARY KEY (id, part), KEY note_idx (quantity)) ENGINE=InnoDB"
    )).await.unwrap();
    connection
        .query_drop(format!(
            "INSERT INTO {name} VALUES (9007199254740992,'a',NULL,12.3400), \
         (9007199254740993,'a','needle',9007199254740993.0001), \
         (9007199254740993,'b','needle other',9007199254740993.0002)"
        ))
        .await
        .unwrap();

    let structure = describe(&mut connection, &table, true).await.unwrap();
    assert_eq!(structure.fields.len(), 4);
    assert!(structure.ddl.contains("CREATE TABLE"));
    assert!(
        structure.writable
            && structure
                .indexes
                .iter()
                .any(|index| index.name == "note_idx")
    );

    let request = |page, filters| PageInput {
        table: table.clone(),
        columns: vec!["note".into()],
        sort: Some(Sort {
            column: "part".into(),
            direction: Direction::Asc,
        }),
        filters,
        page,
        per_page: 1,
    };
    let filters = || {
        vec![Filter {
            column: "id".into(),
            operator: Operator::Eq,
            value: "9007199254740993".into(),
            second: String::new(),
        }]
    };
    let first = read_data(options.clone(), request(0, filters()))
        .await
        .unwrap();
    assert_eq!(first.rows, vec![vec![Some("needle".into())]]);
    assert!(first.has_next && first.editable[0][0]);
    let key = first.keys[0].clone().unwrap();
    assert_eq!(key.len(), 2);

    let second = read_data(options.clone(), request(1, filters()))
        .await
        .unwrap();
    assert_eq!(second.rows, vec![vec![Some("needle other".into())]]);
    assert!(!second.has_next);

    let exact_decimal = Filter {
        column: "quantity".into(),
        operator: Operator::Between,
        value: "9007199254740993.0001".into(),
        second: "9007199254740993.0001".into(),
    };
    let matched = read_data(options.clone(), request(0, vec![exact_decimal]))
        .await
        .unwrap();
    assert_eq!(matched.rows, first.rows);
    assert!(!matched.has_next);

    let filter = Filter {
        column: "note".into(),
        operator: Operator::IsNull,
        value: String::new(),
        second: String::new(),
    };
    let missing = read_data(options.clone(), request(0, vec![filter]))
        .await
        .unwrap();
    assert_eq!(missing.rows, vec![vec![None]]);

    let update = |previous: &str, value: Option<&str>| Change::Update {
        key: key.clone(),
        column: "note".into(),
        previous: Some(previous.into()),
        value: value.map(str::to_owned),
    };
    let wrong = apply(
        options.clone(),
        table.clone(),
        vec![update("needle", Some("temporary")), update("stale", None)],
    )
    .await;
    assert!(matches!(
        wrong,
        Err(Issue {
            code: IssueCode::ChangeConflict,
            ..
        })
    ));
    let unchanged = read_data(options.clone(), request(0, filters()))
        .await
        .unwrap();
    assert_eq!(unchanged.rows, first.rows);

    let other_table = TableRef {
        schema: table.schema.clone(),
        name: format!("tablebee_other_{suffix}"),
    };
    connection
        .query_drop(format!(
            "CREATE TABLE {} (id INT PRIMARY KEY) ENGINE=InnoDB",
            other_table.sql_name()
        ))
        .await
        .unwrap();
    let cross_table = apply_set(
        options.clone(),
        vec![
            StagedChange {
                table: other_table.clone(),
                change: Change::Insert {
                    values: HashMap::from([("id".into(), Some("1".into()))]),
                },
            },
            StagedChange {
                table: table.clone(),
                change: update("stale", None),
            },
        ],
    )
    .await;
    assert!(matches!(
        cross_table,
        Err(Issue {
            code: IssueCode::ChangeConflict,
            ..
        })
    ));
    let other_count: Option<u64> = connection
        .query_first(format!("SELECT COUNT(*) FROM {}", other_table.sql_name()))
        .await
        .unwrap();
    assert_eq!(other_count, Some(0));
    connection
        .query_drop(format!("DROP TABLE {}", other_table.sql_name()))
        .await
        .unwrap();

    let applied = apply(
        options.clone(),
        table.clone(),
        vec![
            update("needle", Some("")),
            Change::Insert {
                values: HashMap::from([
                    ("id".into(), Some("9007199254740994".into())),
                    ("part".into(), Some("c".into())),
                    ("note".into(), None),
                ]),
            },
        ],
    )
    .await
    .unwrap();
    assert_eq!(applied.statements.len(), 2);
    let empty = read_data(options.clone(), request(0, filters()))
        .await
        .unwrap();
    assert_eq!(empty.rows, vec![vec![Some(String::new())]]);
    apply(options.clone(), table.clone(), vec![Change::Delete { key }])
        .await
        .unwrap();
    let survivor = read_data(options, request(0, filters())).await.unwrap();
    assert_eq!(survivor.rows, vec![vec![Some("needle other".into())]]);

    connection
        .query_drop(format!("DROP TABLE {name}"))
        .await
        .unwrap();
}
