// Generates the Reference pages from contracts/ (P-DOCS-01) into
// docs_site.generated_dir, which is gitignored. Run by `npm run generate`,
// `npm run dev` and `npm run build`. Every page listed in
// architecture.yaml#docs_site.generated must have a renderer here.
import { execFileSync } from 'node:child_process';
import { mkdirSync, rmSync, statSync, writeFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { generatedSlug, readContract, repoRoot, slugify } from '../src/lib/nav.mjs';

const architecture = readContract('architecture.yaml');
const spec = readContract('business-spec.yaml');
const openapi = readContract('openapi.yaml');
const docsSite = architecture.docs_site;
const outDir = resolve(repoRoot, docsSite.generated_dir);
const GENERATOR = 'site/scripts/generate-reference.mjs';

// ---- text helpers -----------------------------------------------------------

/** Escapes HTML outside `code spans` and folds whitespace. */
function text(value) {
  if (value === undefined || value === null) return '';
  const parts = String(value).replace(/\s+/g, ' ').trim().split(/(`[^`]*`)/);
  return parts
    .map((part) => (part.startsWith('`') ? part : part.replace(/</g, '&lt;').replace(/>/g, '&gt;')))
    .join('');
}

function cell(value) {
  return text(value).replace(/\|/g, '\\|');
}

function code(value) {
  return `\`${String(value).replace(/\|/g, '\\|')}\``;
}

function table(headers, rows) {
  const lines = [`| ${headers.join(' | ')} |`, `| ${headers.map(() => '---').join(' | ')} |`];
  for (const row of rows) lines.push(`| ${row.join(' | ')} |`);
  return lines.join('\n');
}

function list(items) {
  return items.map((item) => `- ${item}`).join('\n');
}

// ---- provenance ---------------------------------------------------------------

function git(args) {
  return execFileSync('git', args, { cwd: repoRoot, encoding: 'utf8' }).trim();
}

/** Last change of a contract: the commit date, or the file time when it has local edits. */
function changedAt(file) {
  const path = resolve(repoRoot, file);
  try {
    const dirty = git(['status', '--porcelain', '--', file]);
    const committed = git(['log', '-1', '--format=%cI', '--', file]);
    if (!dirty && committed) return new Date(committed);
  } catch {
    // Not a git checkout (e.g. a source tarball): fall back to the file time.
  }
  return statSync(path).mtime;
}

function page({ title, description, sources, body, toc = 3 }) {
  const files = [...new Set(sources.map((s) => s.split('#')[0]))];
  const updated = new Date(Math.max(...files.map((f) => changedAt(f).getTime())));
  const banner = [
    ':::note[Generated page]',
    `Generated from ${sources.map(code).join(', ')} by ${code(GENERATOR)} at build time - do not edit. Change the contract; the page follows.`,
    ':::',
  ].join('\n');
  return [
    '---',
    `title: ${JSON.stringify(title)}`,
    `description: ${JSON.stringify(description)}`,
    `lastUpdated: ${updated.toISOString()}`,
    'editUrl: false',
    `tableOfContents: { minHeadingLevel: 2, maxHeadingLevel: ${toc} }`,
    '---',
    '',
    banner,
    '',
    body.trim(),
    '',
  ].join('\n');
}

function nextSteps(links) {
  return ['## Next steps', '', list(links.map(([label, href, why]) => `[${label}](${href}) - ${why}`))].join('\n');
}

const ref = (name) => `/${generatedSlug(docsSite, name)}/`;

// ---- REST API (openapi.yaml) --------------------------------------------------

const METHODS = ['get', 'post', 'put', 'patch', 'delete', 'head'];

function resolveRef(node) {
  if (!node || !node.$ref) return node;
  const path = node.$ref.replace(/^#\//, '').split('/');
  let target = openapi;
  for (const key of path) target = target?.[key];
  return target;
}

function refName(node) {
  return node?.$ref ? node.$ref.split('/').pop() : null;
}

function schemaLink(name) {
  return `[${name}](#${slugify(name)}-schema)`;
}

function typeOf(schema) {
  if (!schema) return 'any';
  const named = refName(schema);
  if (named) return schemaLink(named);
  if (schema.allOf) return schema.allOf.map(typeOf).filter((t) => t !== 'object').join(' + ') || 'object';
  if (schema.const !== undefined) return `${code(schema.const)} (constant)`;
  let type = Array.isArray(schema.type) ? schema.type.join(' or ') : schema.type ?? 'any';
  if (schema.type === 'array') type = `array of ${typeOf(schema.items)}`;
  if (schema.type === 'object' && schema.additionalProperties && !schema.properties) {
    type = `map of ${typeOf(schema.additionalProperties)}`;
  }
  if (schema.format) type += ` (${schema.format})`;
  if (schema.enum) type += `, one of ${schema.enum.map(code).join(', ')}`;
  return type;
}

function fieldNotes(schema) {
  const notes = [];
  if (schema.description) notes.push(cell(schema.description));
  if (schema.default !== undefined) notes.push(`Default ${code(JSON.stringify(schema.default))}.`);
  if (schema.minimum !== undefined || schema.maximum !== undefined) {
    notes.push(`Range ${schema.minimum ?? '-'} to ${schema.maximum ?? '-'}.`);
  }
  return notes.join(' ');
}

function fieldsTable(schema) {
  const required = new Set(schema.required ?? []);
  const props = Object.entries(schema.properties ?? {});
  if (!props.length) return '';
  return table(
    ['Field', 'Type', 'Required', 'Notes'],
    props.map(([name, prop]) => [code(name), typeOf(prop), required.has(name) ? 'yes' : '', fieldNotes(prop)]),
  );
}

/** A request or response schema: a link to a named schema, or its fields inline. */
function bodyBlock(label, schema) {
  if (!schema) return '';
  const named = refName(schema);
  if (named) return `**${label}:** ${schemaLink(named)}`;
  const fields = fieldsTable(schema);
  return fields ? `**${label}:** ${typeOf(schema)}\n\n${fields}` : `**${label}:** ${typeOf(schema)}`;
}

function jsonSchemaOf(content) {
  return content?.['application/json']?.schema;
}

function operations() {
  const ops = [];
  for (const [path, item] of Object.entries(openapi.paths ?? {})) {
    for (const method of METHODS) {
      const op = item[method];
      if (op) ops.push({ path, method, op });
    }
  }
  return ops;
}

function summaryOf(op) {
  if (op.summary) return op.summary;
  if (op.description) return op.description;
  const ok = Object.entries(op.responses ?? {}).find(([status]) => status.startsWith('2'));
  return ok ? resolveRef(ok[1])?.description ?? '' : '';
}

function securityOf(op) {
  const schemes = (op.security ?? openapi.security ?? []).flatMap((s) => Object.keys(s));
  return schemes.map(code).join(', ') || 'none';
}

function parametersOf(op) {
  const params = (op.parameters ?? []).map(resolveRef).filter(Boolean);
  if (!params.length) return '';
  return table(
    ['Parameter', 'In', 'Type', 'Notes'],
    params.map((p) => [
      code(p.name),
      p.in + (p.required ? ', required' : ''),
      typeOf(p.schema),
      fieldNotes({ ...p.schema, description: p.description }),
    ]),
  );
}

function responsesOf(op) {
  const rows = [];
  for (const [status, raw] of Object.entries(op.responses ?? {})) {
    const response = resolveRef(raw);
    const schema = jsonSchemaOf(response?.content);
    const named = refName(schema);
    const shape = schema ? (named ? schemaLink(named) : typeOf(schema)) : 'no body';
    rows.push([code(status), shape, cell(response?.description)]);
  }
  return table(['Status', 'Body', 'Meaning'], rows);
}

function inlineResponseFields(op) {
  for (const [status, raw] of Object.entries(op.responses ?? {})) {
    if (!status.startsWith('2')) continue;
    const schema = jsonSchemaOf(resolveRef(raw)?.content);
    if (schema && !refName(schema) && schema.properties) {
      return `**Response ${status} fields:**\n\n${fieldsTable(schema)}`;
    }
  }
  return '';
}

function operationBlock({ path, method, op }) {
  const served = op['x-served-by'] ?? 'metastore';
  const request = jsonSchemaOf(op.requestBody?.content);
  return [
    `### ${op.operationId}`,
    '',
    `${code(`${method.toUpperCase()} /api${path}`)}`,
    '',
    text(summaryOf(op)),
    '',
    list([
      `**Authorization (x-authz):** ${(op['x-authz'] ?? []).map(code).join(', ')}`,
      `**Served by:** ${code(served)}`,
      `**Token:** ${securityOf(op)}`,
    ]),
    '',
    parametersOf(op),
    '',
    bodyBlock(`Request body${op.requestBody?.required ? '' : ' (optional)'}`, request),
    '',
    responsesOf(op),
    '',
    inlineResponseFields(op),
  ]
    .filter((line, index, all) => !(line === '' && all[index - 1] === ''))
    .join('\n');
}

function renderRestApi() {
  const ops = operations();
  const tags = (openapi.tags ?? []).map((t) => t.name);
  const sections = [];
  let groups = 0;
  for (const tag of tags) {
    const tagged = ops.filter(({ op }) => (op.tags ?? [])[0] === tag);
    if (!tagged.length) continue;
    groups += 1;
    sections.push(`## ${tag}`);
    sections.push(
      table(
        ['Operation', 'Method and path', 'Authorization'],
        tagged.map(({ path, method, op }) => [
          `[${op.operationId}](#${op.operationId.toLowerCase()})`,
          code(`${method.toUpperCase()} /api${path}`),
          (op['x-authz'] ?? []).map(code).join(', '),
        ]),
      ),
    );
    for (const entry of tagged) sections.push(operationBlock(entry));
  }

  const planned = Object.entries(openapi['x-planned-operations'] ?? {});
  const plannedText = planned.length
    ? table(
        ['Method and path', 'Operation'],
        planned.flatMap(([path, item]) =>
          Object.entries(item).map(([method, op]) => [code(`${method.toUpperCase()} /api${path}`), code(op.operationId)]),
        ),
      )
    : 'None. Every specified operation is implemented and listed above.';

  const schemes = Object.entries(openapi.components?.securitySchemes ?? {}).map(
    ([name, scheme]) => `### ${name}\n\n${code(`${scheme.type} ${scheme.scheme ?? ''}`.trim())}. ${text(scheme.description)}`,
  );

  const schemas = Object.entries(openapi.components?.schemas ?? {}).map(([name, schema]) => {
    const parts = [`### ${name} schema`, ''];
    if (schema.description) parts.push(text(schema.description), '');
    const fields = schema.properties ? fieldsTable(schema) : `Type: ${typeOf(schema)}`;
    parts.push(fields);
    return parts.join('\n');
  });

  const body = [
    `${text(openapi.info.title)} version ${code(openapi.info.version)}, OpenAPI ${code(openapi.openapi)}. ${ops.length} operations in ${groups} groups. Every path below is relative to the server root; the metastore serves all of them except those whose **Served by** names another component.`,
    '',
    text(openapi.info.description),
    '',
    'Each operation lists its `x-authz` checks: `check <type> <PRIVILEGE>` denies unless the caller holds the privilege, `filter <type> <PRIVILEGE>` narrows the response to what the caller holds it on, `authenticated` needs only a valid token, and a trailing `when external` applies the check to external engines only.',
    '',
    ...sections,
    '',
    '## Planned operations',
    '',
    plannedText,
    '',
    '## Tokens',
    '',
    ...schemes,
    '',
    '## Schemas',
    '',
    ...schemas,
    '',
    nextSteps([
      ['Authentication', '/develop/authentication/', 'get a token and call the API'],
      ['Privileges', ref('Privileges'), 'what each privilege in an x-authz check means'],
      ['Error codes', ref('Error codes'), 'every error_code the API returns'],
    ]),
  ].join('\n\n');

  return page({
    title: 'REST API',
    description: 'Every Noddle Lake API operation, its authorization checks and its request and response shapes.',
    sources: ['contracts/openapi.yaml'],
    body,
    toc: 2,
  });
}

// ---- Privileges (business-spec.yaml) ---------------------------------------------

function renderPrivileges() {
  const securables = table(
    ['Securable type', 'Parent'],
    spec.securables.map((s) => [code(s.type), code(s.parent)]),
  );
  const privileges = table(
    ['Privilege', 'Applies to', 'Requires on ancestors', 'Notes'],
    spec.privileges.map((p) => {
      const notes = [];
      if (p.note) notes.push(cell(p.note));
      if (p.excludes) notes.push(`Excludes ${p.excludes.map(code).join(', ')}.`);
      if (p.granted_by) notes.push(`Granted by: ${code(p.granted_by)}.`);
      if (p.note_browse) notes.push(cell(p.note_browse));
      return [`**${p.name}**`, p.applies_to.map(code).join(', '), (p.requires ?? []).map(code).join(', '), notes.join(' ')];
    }),
  );
  const bySecurable = table(
    ['Securable type', 'Privileges that can be granted on it'],
    spec.securables.map((s) => [
      code(s.type),
      spec.privileges
        .filter((p) => p.applies_to.includes(s.type))
        .map((p) => p.name)
        .join(', '),
    ]),
  );
  const ladders = (groups) =>
    groups
      .map((g) =>
        [
          `### ${g.type}`,
          '',
          `Levels, lowest first (each includes the ones before it): ${g.levels.map(code).join(' < ')}.`,
          '',
          list((g.notes ?? []).map(text)),
        ].join('\n'),
      )
      .join('\n\n');
  const binding = spec.workspace_binding;

  const body = [
    'Privileges follow Databricks Unity Catalog semantics (ADR-003). Grants on a catalog or schema inherit to its current and future children; grants on the metastore do not inherit. A privilege takes effect only with the usage privileges listed under **Requires on ancestors**.',
    '## Securable hierarchy',
    securables,
    '## Privileges',
    privileges,
    '## By securable type',
    bySecurable,
    '## Ownership',
    list(spec.ownership_rules.map(text)),
    '## Workspace object ACLs',
    ladders(spec.workspace_objects ?? []),
    '## Administrative scopes',
    ladders(spec.admin_scopes ?? []),
    '## Workspace bindings',
    `Isolation modes: ${binding.isolation_modes.map(code).join(', ')}. Binding types: ${binding.binding_types.map(code).join(', ')}.`,
    list(binding.rules.map(text)),
    '## Identity',
    list([`Source: ${text(spec.identity.source)}`, `Membership: ${text(spec.identity.membership_ssot)}`, ...spec.identity.rules.map(text)]),
    nextSteps([
      ['Privileges and ownership', '/guides/governance/privileges-and-ownership/', 'grant, revoke and transfer ownership with the API'],
      ['Workspaces and bindings', '/guides/governance/workspaces-and-bindings/', 'isolate a catalog to some workspaces'],
      ['REST API', ref('REST API'), 'which check each operation makes'],
    ]),
  ].join('\n\n');

  return page({
    title: 'Privileges',
    description: 'The privilege matrix, ownership rules, ACL ladders and workspace binding rules.',
    sources: ['contracts/business-spec.yaml#privileges'],
    body,
  });
}

// ---- Error codes (business-spec.yaml) ---------------------------------------------

function renderErrors() {
  const schemas = openapi.components.schemas;
  const iceberg = schemas.IcebergErrorResponse?.properties?.error?.properties?.type?.description;
  const scim = schemas.ScimErrorResponse;
  const body = [
    `Errors from the UC-compatible API and the ${code('/api/1.0/lake')} extensions use the ${schemaLinkAbs('ErrorResponse')} shape: ${code('{"error_code": "...", "message": "..."}')}.`,
    '## Error codes',
    table(
      ['HTTP', 'error_code', 'When', 'UI behaviour'],
      spec.errors.map((e) => [code(e.http), code(e.message), cell(e.when), code(e.fe_behaviour)]),
    ),
    '## Iceberg REST errors',
    `Operations tagged ${code('iceberg')} use the Apache Iceberg REST error model (${schemaLinkAbs('IcebergErrorResponse')}), because Iceberg clients parse it. Error types: ${text(iceberg)}`,
    '## SCIM errors',
    `Operations tagged ${code('identity')} use the SCIM 2.0 error model (${schemaLinkAbs('ScimErrorResponse')}). ${code('detail')}: ${text(scim?.properties?.detail?.description)} ${code('scimType')} values: ${(scim?.properties?.scimType?.enum ?? []).map(code).join(', ')}.`,
    '## User-facing messages',
    table(
      ['Key', 'Message'],
      Object.entries(spec.copy).map(([key, message]) => [code(key), cell(message)]),
    ),
    nextSteps([
      ['REST API', ref('REST API'), 'the operations that return these errors'],
      ['Privileges', ref('Privileges'), 'what a PERMISSION_DENIED is checked against'],
      ['Authentication', '/develop/authentication/', 'avoid UNAUTHENTICATED'],
    ]),
  ].join('\n\n');
  return page({
    title: 'Error codes',
    description: 'Every error code the Noddle Lake API returns, with its HTTP status.',
    sources: ['contracts/business-spec.yaml#errors', 'contracts/openapi.yaml'],
    body,
  });
}

function schemaLinkAbs(name) {
  return `[${name}](${ref('REST API')}#${slugify(name)}-schema)`;
}

// ---- Deployment modes (business-spec offerings + architecture placement) ---------

const MODE_LABEL = { saas: 'SaaS', hybrid: 'Hybrid', byoc: 'BYOC' };
const PLACE_LABEL = { ours: 'ours', customer: 'customer' };
const DEPLOY_DECISIONS = ['ADR-002', 'ADR-017', 'ADR-019', 'ADR-020'];

function renderDeploymentModes() {
  const modes = spec.offerings.map((o) => o.id);
  const offerings = table(
    ['Mode', 'Promise', 'Customer data leaves the customer account', 'What may leave'],
    spec.offerings.map((o) => [
      `**${MODE_LABEL[o.id] ?? o.id}**`,
      cell(o.text),
      code(o.customer_data_leaves_customer_account),
      (o.may_leave ?? []).map(code).join(', '),
    ]),
  );
  const placement = table(
    ['Component', 'Plane', ...modes.map((m) => MODE_LABEL[m] ?? m)],
    architecture.components.map((c) => [code(c.id), c.plane, ...modes.map((m) => PLACE_LABEL[c.placement[m]])]),
  );
  const options = architecture.components
    .filter((c) => c.hybrid_option)
    .map((c) => `${code(c.id)}: ${text(c.hybrid_option)}`);
  const holds = architecture.components
    .filter((c) => c.holds)
    .map((c) => `${code(c.id)} holds ${c.holds.map(code).join(', ')}`);
  const tiers = Object.entries(architecture.metadata_tiers).map(
    ([tier, items]) => `**${tier}:** ${items.map(text).join(', ')}`,
  );
  const decisions = table(
    ['Decision', 'Title', 'Status', 'Until decided'],
    architecture.decisions
      .filter((d) => DEPLOY_DECISIONS.includes(d.id))
      .map((d) => [code(d.id), cell(d.title), d.status, cell(d.default_if_unresolved ?? '')]),
  );
  const body = [
    `The deployment mode decides where each plane runs; the code is the same in every mode (P-DEPLOY-01). ${code('ours')} means our cloud account, ${code('customer')} the customer's.`,
    '![Deployment modes: where the control, governance and data planes run in SaaS, hybrid and BYOC](/diagrams/deployment-modes.svg)',
    '## Modes',
    offerings,
    '## Component placement',
    placement,
    options.length ? `Hybrid options:\n\n${list(options)}` : '',
    '## What each component holds',
    list(holds),
    '## Metadata tiers',
    'M1 is catalog metadata that may sit in the control plane; M2 can reveal values, so it stays with the data.',
    list(tiers),
    '## Decisions that shape the modes',
    decisions,
    nextSteps([
      ['Deployment modes guide', '/guides/admin/deployment-modes/', 'what is available today and how to choose'],
      ['Data boundary', '/guides/security/data-boundary/', 'what never leaves the customer account'],
      ['Glossary', ref('Glossary'), 'the planes and components named here'],
    ]),
  ]
    .filter(Boolean)
    .join('\n\n');
  return page({
    title: 'Deployment modes',
    description: 'SaaS, hybrid and BYOC: the promise of each mode and where every component runs.',
    sources: ['contracts/business-spec.yaml#offerings', 'contracts/architecture.yaml#components'],
    body,
  });
}

// ---- Glossary (architecture planes and components, business-spec terms) ----------

function renderGlossary() {
  const sm = spec.state_machine;
  const body = [
    'Terms used across these docs, taken from the contracts.',
    '![Architecture: control, governance and data planes and their components](/diagrams/architecture.svg)',
    '## Planes',
    table(
      ['Plane', 'Holds'],
      architecture.planes.map((p) => [`**${p.id}**`, cell(p.holds.join(', ') + (p.note ? `. ${p.note}` : ''))]),
    ),
    '## Components',
    table(
      ['Component', 'Plane', 'Technology', 'Does'],
      architecture.components.map((c) => [code(c.id), c.plane, cell(c.tech), cell(c.does ?? '')]),
    ),
    '## Metadata tiers',
    list(Object.entries(architecture.metadata_tiers).map(([tier, items]) => `**${tier}:** ${items.map(text).join(', ')}`)),
    '## Actors',
    table(
      ['Role', 'Who', 'Can'],
      spec.actors.map((a) => [code(a.role), cell(a.who), a.can.map(code).join(', ')]),
    ),
    '## Capabilities',
    table(['ID', 'Capability'], spec.capabilities.map((c) => [code(c.id), cell(c.text)])),
    '## Job states',
    `A job starts ${code(sm.initial)} and ends in one of ${sm.terminal.map(code).join(', ')}.`,
    table(
      ['Action', 'Role', 'From', 'To'],
      sm.transitions.map((t) => [code(t.action), code(t.role), code(t.from), code(t.to)]),
    ),
    list(sm.invariants.map(text)),
    nextSteps([
      ['Concepts', '/get-started/concepts/', 'how the pieces fit together'],
      ['Deployment modes', ref('Deployment modes'), 'where each component runs'],
      ['Privileges', ref('Privileges'), 'the securables and their privileges'],
    ]),
  ].join('\n\n');
  return page({
    title: 'Glossary',
    description: 'Planes, components, actors, capabilities and job states, from the contracts.',
    sources: ['contracts/architecture.yaml#planes', 'contracts/business-spec.yaml'],
    body,
  });
}

// ---- main -------------------------------------------------------------------

const RENDERERS = {
  'Reference/REST API': renderRestApi,
  'Reference/Privileges': renderPrivileges,
  'Reference/Error codes': renderErrors,
  'Reference/Deployment modes': renderDeploymentModes,
  'Reference/Glossary': renderGlossary,
};

rmSync(outDir, { recursive: true, force: true });
mkdirSync(outDir, { recursive: true });
for (const entry of docsSite.generated) {
  const render = RENDERERS[entry.page];
  if (!render) throw new Error(`no renderer for generated page ${entry.page} (${GENERATOR})`);
  const name = entry.page.split('/').pop();
  const file = resolve(repoRoot, 'site/src/content/docs', `${generatedSlug(docsSite, name)}.md`);
  writeFileSync(file, render());
}
console.log(`generate-reference: ${docsSite.generated.length} pages -> ${docsSite.generated_dir}`);
