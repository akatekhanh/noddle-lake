use super::*;
use sqlparser::dialect::DuckDbDialect;
use sqlparser::parser::Parser;

fn args(sql: &str) -> Vec<FunctionArg> {
    let expr = Parser::new(&DuckDbDialect {})
        .try_with_sql(sql)
        .unwrap()
        .parse_expr()
        .unwrap();
    let Expr::Function(f) = expr else {
        panic!("{expr:?}")
    };
    let sqlparser::ast::FunctionArguments::List(l) = f.args else {
        panic!()
    };
    l.args
}

#[test]
fn parses_named_and_positional_arguments() {
    let c = parse_args(&args(
        "vector_search(index => 'main.docs.idx', query_text => 'rust', num_results => 5, query_type => 'hybrid', filters => '{\"lang\": \"en\"}', columns => ['id', 'body'])",
    ))
    .unwrap();
    assert_eq!(c.index, "main.docs.idx");
    assert_eq!(c.num_results, 5);
    assert!(c.hybrid);
    assert_eq!(c.columns, vec!["id", "body"]);
    assert_eq!(body(&c)["num_results"], 20);
    let p = parse_args(&args("vector_search('i', 'q', 3)")).unwrap();
    assert_eq!((p.index.as_str(), p.num_results), ("i", 3));
    let v = parse_args(&args(
        "vector_search(index => 'i', query_vector => [0.5, -1])",
    ))
    .unwrap();
    assert_eq!(v.query_vector, Some(vec![0.5, -1.0]));
}

#[test]
fn refuses_bad_arguments() {
    for sql in [
        "vector_search(query_text => 'q')",
        "vector_search(index => 'i')",
        "vector_search(index => 'i', query_text => 'q', num_results => 1000)",
        "vector_search(index => 'i', query_text => col)",
        "vector_search(index => 'i', query_text => 'q', filters => 'x')",
        "vector_search(index => 'i', query_text => 'q', query_type => 'FULL')",
    ] {
        let e = parse_args(&args(sql)).unwrap_err();
        assert!(
            e.to_string()
                .starts_with("INVALID_PARAMETER_VALUE: vector_search: "),
            "{sql}: {e}"
        );
    }
}

#[test]
fn fuses_keyword_hits_into_the_ranking() {
    let a = VectorAnswer {
        columns: vec!["id".into(), "body".into(), "score".into()],
        rows: vec![
            vec![json!(1), json!("about cats"), json!(0.9)],
            vec![json!(2), json!("rust borrow checker"), json!(0.8)],
            vec![json!(3), json!("dogs"), json!(0.7)],
        ],
    };
    let f = fuse(a, "rust checker", 2);
    assert_eq!(f.rows.len(), 2);
    assert_eq!(f.rows[0][0], json!(2));
}

#[test]
fn renders_a_typed_values_relation() {
    let a = VectorAnswer {
        columns: vec!["id".into(), "body".into(), "score".into()],
        rows: vec![
            vec![json!(1), json!("it's"), json!(0.5)],
            vec![json!(2), json!(null), json!(1)],
        ],
    };
    assert_eq!(
        relation_sql(&a),
        "SELECT CAST(c0 AS BIGINT) AS \"id\", CAST(c1 AS VARCHAR) AS \"body\", CAST(c2 AS DOUBLE) AS \"score\" FROM (VALUES (1, 'it''s', 0.5), (2, NULL, 1)) AS v(c0, c1, c2)"
    );
    let empty = VectorAnswer {
        columns: vec!["id".into()],
        rows: vec![],
    };
    assert_eq!(
        relation_sql(&empty),
        "SELECT CAST(NULL AS VARCHAR) AS \"id\", CAST(NULL AS DOUBLE) AS \"score\" WHERE false"
    );
    assert_eq!(path_name("main.docs.idx"), "main.docs.idx");
    assert_eq!(path_name("a b/c"), "a%20b%2Fc");
}
