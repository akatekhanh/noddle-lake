// One short line per console area for the start pages' quick actions (UI
// copy; the contract's `does` lines are written for builders). Keyed by the
// area id of each console's registry; an area without a line shows none.

export const WORKSPACE_HINTS: Record<string, string> = {
  catalog: "Browse catalogs, schemas and tables",
  sql: "Write and run SQL on a warehouse",
  jobs: "Submit SQL jobs and follow their runs",
  workflows: "Chain tasks with schedules and triggers",
  compute: "Warehouses and engines for your work",
  insights: "Query history and the slowest statements",
  dashboards: "Charts and filters over SQL datasets",
  marts: "Serving copies for apps and dashboards",
  oltp: "Operational Postgres databases",
  models: "Registered models and their versions",
  serving: "Endpoints that serve models",
  ai_gateway: "Route and govern model calls",
  vector_search: "Indexes for similarity search",
  features: "Feature tables for training and serving",
  playground: "Try prompts against an endpoint",
  qa: "Ask questions of curated data in plain language",
  mcp: "Use your data as tools from AI clients",
  agents: "Serve and test agents with tools",
  evaluation: "Score answers with judges on a dataset",
  review: "Rate an agent's answers and correct them",
  settings: "Members, access and workspace options",
};

export const ACCOUNT_HINTS: Record<string, string> = {
  workspaces: "Create workspaces and manage their members",
  identity: "Users, groups and service principals",
  catalog: "Metastores, credentials and locations",
  data_planes: "Deployment mode and data-plane agents",
  audit: "Who did what, and when",
  system_tables: "System tables and their export state",
  billing: "Usage, invoices and payment",
};

export const PLATFORM_HINTS: Record<string, string> = {
  accounts: "Create, suspend and review accounts",
  billing: "Plans, invoices and credits",
  cost: "Cloud cost and margin per account",
  fleet: "Data planes, deployments and releases",
  support: "Support access requests and notices",
  staff: "Staff, roles and the platform audit log",
};
