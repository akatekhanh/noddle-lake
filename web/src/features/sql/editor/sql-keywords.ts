// Words the SQL editor highlights and completes. Read-only SQL is what the
// warehouse and the serving engine accept, so the list leans on query
// syntax; it is a highlighting aid, not a grammar.

const KEYWORD_LIST = [
  "ALL", "AND", "ANTI", "ANY", "ARRAY", "AS", "ASC", "ASOF", "BETWEEN", "BOTH", "BY", "CASE", "CAST", "COLLATE", "CROSS",
  "CUBE", "CURRENT", "DESC", "DESCRIBE", "DISTINCT", "ELSE", "END", "ESCAPE", "EXCEPT", "EXCLUDE", "EXISTS", "EXPLAIN",
  "FALSE", "FETCH", "FILTER", "FIRST", "FOLLOWING", "FOR", "FROM", "FULL", "GLOB", "GROUP", "GROUPING", "HAVING", "ILIKE",
  "IN", "INNER", "INTERSECT", "INTERVAL", "INTO", "IS", "JOIN", "LAST", "LATERAL", "LEADING", "LEFT", "LIKE", "LIMIT",
  "MATERIALIZED", "NATURAL", "NOT", "NULL", "NULLS", "OFFSET", "ON", "OR", "ORDER", "OUTER", "OVER", "PARTITION", "PIVOT",
  "POSITIONAL", "PRECEDING", "QUALIFY", "RANGE", "RECURSIVE", "REPLACE", "RIGHT", "ROLLUP", "ROW", "ROWS", "SAMPLE", "SELECT",
  "SEMI", "SETTINGS", "SHOW", "SIMILAR", "SOME", "TABLE", "TABLESAMPLE", "THEN", "TIES", "TRAILING", "TRUE", "UNBOUNDED",
  "UNION", "UNNEST", "UNPIVOT", "USING", "VALUES", "WHEN", "WHERE", "WINDOW", "WITH", "WITHIN",
  // Statements the engines refuse still read as keywords.
  "ALTER", "ATTACH", "CALL", "COPY", "CREATE", "DELETE", "DETACH", "DROP", "GRANT", "INSERT", "MERGE", "REVOKE", "SET",
  "TRUNCATE", "UPDATE", "USE",
  // Types, for CAST(x AS ...).
  "BIGINT", "BLOB", "BOOLEAN", "CHAR", "DATE", "DECIMAL", "DOUBLE", "FLOAT", "HUGEINT", "INT", "INTEGER", "JSON", "LIST",
  "MAP", "NUMERIC", "REAL", "SMALLINT", "STRUCT", "TEXT", "TIME", "TIMESTAMP", "TINYINT", "UUID", "VARCHAR",
];

/** Words a bare name must not be (a completion quotes them). */
const RESERVED_LIST = [
  "ALL", "AND", "ANY", "AS", "ASC", "BETWEEN", "BY", "CASE", "CAST", "CREATE", "CROSS", "DESC", "DISTINCT", "ELSE", "END",
  "EXCEPT", "EXISTS", "FALSE", "FETCH", "FOR", "FROM", "FULL", "GROUP", "HAVING", "IN", "INNER", "INTERSECT", "INTO", "IS",
  "JOIN", "LEFT", "LIKE", "LIMIT", "NATURAL", "NOT", "NULL", "OFFSET", "ON", "OR", "ORDER", "OUTER", "RIGHT", "SELECT",
  "TABLE", "THEN", "TRUE", "UNION", "USING", "WHEN", "WHERE", "WINDOW", "WITH",
];

/** Functions highlighted (when followed by "(") and offered by completion. */
const FUNCTION_LIST = [
  "ABS", "AVG", "BOOL_AND", "BOOL_OR", "CEIL", "COALESCE", "CONCAT", "COUNT", "COUNT_IF", "CUME_DIST", "CURRENT_DATE",
  "CURRENT_TIMESTAMP", "DATE_DIFF", "DATE_PART", "DATE_TRUNC", "DENSE_RANK", "EXTRACT", "FIRST_VALUE", "FLOOR", "GREATEST",
  "IF", "IFNULL", "LAG", "LAST_VALUE", "LEAD", "LEAST", "LENGTH", "LIST_AGG", "LOWER", "LTRIM", "MAX", "MEDIAN", "MIN",
  "NOW", "NTILE", "NULLIF", "PERCENT_RANK", "QUANTILE", "RANK", "REGEXP_MATCHES", "REGEXP_REPLACE", "REPLACE", "ROUND",
  "ROW_NUMBER", "RTRIM", "SPLIT_PART", "STDDEV", "STRFTIME", "STRING_AGG", "STRPTIME", "SUBSTRING", "SUM", "TRIM",
  "TRY_CAST", "UPPER", "VARIANCE",
  // AI functions (business-spec ai.ai_functions); vector_search is a table function.
  "AI_ANALYZE_SENTIMENT", "AI_CLASSIFY", "AI_EXTRACT", "AI_FIX_GRAMMAR", "AI_GEN", "AI_MASK", "AI_QUERY", "AI_SIMILARITY",
  "AI_SUMMARIZE", "AI_TRANSLATE", "VECTOR_SEARCH",
  // A metric view's measures are read through MEASURE(<name>) (business-spec metric_views).
  "MEASURE",
];

export const KEYWORDS = new Set(KEYWORD_LIST);
export const RESERVED = new Set(RESERVED_LIST);
export const FUNCTIONS = new Set(FUNCTION_LIST);

/** Completion vocabulary: keywords first, then functions, uppercase. */
export const VOCABULARY: { word: string; kind: "keyword" | "function" }[] = [
  ...KEYWORD_LIST.map((word) => ({ word, kind: "keyword" as const })),
  ...FUNCTION_LIST.filter((f) => !KEYWORDS.has(f)).map((word) => ({ word, kind: "function" as const })),
];
