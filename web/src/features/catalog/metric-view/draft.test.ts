import { draftDefinition, draftFields, draftName, fieldName, isNumericColumn, yamlScalar } from "./draft";
import { previewSql } from "./sample-query";
import { lineOfPath } from "./yaml-path";

const columns = [
  { name: "id", type_name: "LONG", type_text: "long" },
  { name: "region", type_name: "STRING", type_text: "string", comment: "Sales region: code" },
  { name: "amount", type_name: "DECIMAL", type_text: "decimal(12,2)" },
  { name: "Unit Price", type_name: "DOUBLE", type_text: "double" },
  { name: "customer_id", type_name: "INT", type_text: "int" },
  { name: "ordered_at", type_name: "TIMESTAMP", type_text: "timestamp" },
];

describe("metric view draft", () => {
  it("tells numeric columns apart by type name or type text", () => {
    expect(isNumericColumn({ type_name: "DECIMAL" })).toBe(true);
    expect(isNumericColumn({ type_text: "decimal(10,2)" })).toBe(true);
    expect(isNumericColumn({ type_name: "BIGINT" })).toBe(true);
    expect(isNumericColumn({ type_name: "STRING" })).toBe(false);
    expect(isNumericColumn({ type_name: "DATE" })).toBe(false);
  });

  it("makes numbers sum and average measures, keys and the rest dimensions, plus a row count", () => {
    const { dimensions, measures } = draftFields({ columns });
    expect(dimensions.map((d) => [d.name, d.expr])).toEqual([
      ["id", "source.id"],
      ["region", "source.region"],
      ["customer_id", "source.customer_id"],
      ["ordered_at", "source.ordered_at"],
    ]);
    expect(measures.map((m) => [m.name, m.expr])).toEqual([
      ["count", "COUNT(*)"],
      ["sum_amount", "SUM(source.amount)"],
      ["avg_amount", "AVG(source.amount)"],
      ["sum_unit_price", 'SUM(source."Unit Price")'],
      ["avg_unit_price", 'AVG(source."Unit Price")'],
    ]);
    expect(dimensions[1]!.comment).toBe("Sales region: code");
  });

  it("keeps names unique across dimensions and measures", () => {
    const { dimensions, measures } = draftFields({ columns: [{ name: "count", type_name: "STRING" }, { name: "x", type_name: "INT" }, { name: "X", type_name: "INT" }] });
    expect(dimensions.map((d) => d.name)).toEqual(["count_2"]);
    expect(measures.map((m) => m.name)).toEqual(["count", "sum_x", "avg_x", "sum_x_2", "avg_x_2"]);
  });

  it("renders block YAML with the source and quotes what needs quoting", () => {
    const yaml = draftDefinition({ source: "main.sales.orders", columns });
    expect(yaml.startsWith("version: 0.1\nsource: main.sales.orders\ndimensions:\n  - name: id\n    expr: source.id\n")).toBe(true);
    expect(yaml).toContain('    comment: "Sales region: code"\n');
    expect(yaml).toContain('    expr: "SUM(source.\\"Unit Price\\")"\n');
    expect(yaml).toContain("measures:\n  - name: count\n    expr: COUNT(*)\n");
    expect(draftDefinition({ source: "a.b.c", columns: [] })).toBe("version: 0.1\nsource: a.b.c\ndimensions: []\nmeasures:\n  - name: count\n    expr: COUNT(*)\n    comment: Number of rows\n");
  });

  it("names fields and drafts as identifiers", () => {
    expect(fieldName("Unit Price")).toBe("unit_price");
    expect(fieldName("2024 total")).toBe("c_2024_total");
    expect(draftName("Orders 2024")).toBe("orders_2024_metrics");
    expect(yamlScalar("true")).toBe('"true"');
    expect(yamlScalar("status <> 'cancelled'")).toBe("status <> 'cancelled'");
  });
});

describe("preview query", () => {
  it("selects the first dimensions and measures through MEASURE(), grouped by all", () => {
    const spec = {
      dimensions: [{ name: "region", expr: "x" }, { name: "Order Day", expr: "x" }],
      measures: [{ name: "revenue", expr: "SUM(x)" }, { name: "orders", expr: "COUNT(*)" }],
    };
    expect(previewSql("main.sales.sales_metrics", spec)).toBe(
      'SELECT region, "Order Day", MEASURE(revenue), MEASURE(orders) FROM main.sales.sales_metrics GROUP BY ALL LIMIT 100',
    );
    expect(previewSql("a.b.c", { dimensions: [], measures: [{ name: "n", expr: "COUNT(*)" }] })).toBe("SELECT MEASURE(n) FROM a.b.c LIMIT 100");
    expect(previewSql("a.b.c", { dimensions: [], measures: [] })).toBeNull();
  });
});

describe("YAML path lines", () => {
  const yaml = [
    "version: 0.1",
    "source: main.sales.orders",
    "joins:",
    "  - name: customers",
    "    source: main.sales.customers",
    "    on: source.customer_id = customers.id",
    "    joins:",
    "      - name: regions",
    "        source: main.sales.regions",
    "        using: [region_id]",
    "dimensions:",
    "- name: region",
    "  expr: customers.region",
    "measures:",
    "  - name: revenue",
    "    expr: SUM(source.amount)",
    "",
    "  - name: orders",
    "    # a comment",
    "    expr: COUNT(*)",
  ].join("\n");

  it("finds keys, list items and nested joins", () => {
    expect(lineOfPath(yaml, "source")).toBe(1);
    expect(lineOfPath(yaml, "measures[1].expr")).toBe(19);
    expect(lineOfPath(yaml, "measures[0]")).toBe(14);
    expect(lineOfPath(yaml, "measures[0].name")).toBe(14);
    expect(lineOfPath(yaml, "dimensions[0].expr")).toBe(12);
    expect(lineOfPath(yaml, "joins[0].on")).toBe(5);
    expect(lineOfPath(yaml, "joins[0].joins[0].using")).toBe(9);
  });

  it("stops at the deepest part found, and has no line for the document", () => {
    expect(lineOfPath(yaml, "")).toBeNull();
    expect(lineOfPath(yaml, "filter")).toBeNull();
    expect(lineOfPath(yaml, "measures[5].expr")).toBe(13);
    expect(lineOfPath(yaml, "measures[1].format")).toBe(17);
  });
});
