type DemoChoice = { value: string; label: string };
type DemoField = {
  sys_id: string;
  owner_table: string;
  name: string;
  label: string;
  field_type: string;
  max_length: number | null;
  mandatory: boolean;
  read_only: boolean;
  reference_table: string | null;
  default_value: unknown;
  choices: DemoChoice[];
  ordinal: number;
  is_active: boolean;
  is_custom: boolean;
  is_protected: boolean;
};
type DemoTable = {
  name: string;
  label: string;
  plural_label: string;
  description: string;
  parent_table: string | null;
  is_extendable: boolean;
  is_active: boolean;
  fields: DemoField[];
};
type DemoRecord = {
  sys_id: string;
  data: Record<string, unknown>;
  sys_created_on: string;
  sys_created_by: string;
  sys_updated_on: string;
  sys_updated_by: string;
  sys_mod_count: number;
};
type DemoUser = {
  sys_id: string;
  username: string;
  display_name: string;
  email: string | null;
  active: boolean;
  roles: string[];
};
type DemoGroup = {
  sys_id: string;
  name: string;
  description: string;
  active: boolean;
  members: string[];
  roles: string[];
};
type DemoAcl = {
  sys_id: string;
  table_name: string;
  field_name: string | null;
  operation: string;
  effect: string;
  role_name: string | null;
  group_name: string | null;
  condition: Record<string, unknown>;
};
type DemoState = {
  tables: DemoTable[];
  records: Record<string, DemoRecord[]>;
  users: DemoUser[];
  groups: DemoGroup[];
  acls: DemoAcl[];
};

const DATABASE_NAME = "global-eod-incident-system-demo";
const DATABASE_VERSION = 1;
const STORE_NAME = "workspace";
const STATE_KEY = "demo";
const ADMIN_ID = "demo-admin";
const DATABASES = [
  {
    name: "task",
    label: "Task",
    plural_label: "Tasks",
    description: "Common base record for work items",
    parent_table: null,
    is_extendable: true,
    fields: [
      field("task", "number", "Number", "string", true),
      field("task", "short_description", "Short Description", "string", true),
      field("task", "description", "Description", "string"),
      field("task", "state", "State", "choice", true, null, [
        ["new", "New"], ["in_progress", "In Progress"], ["on_hold", "On Hold"],
        ["resolved", "Resolved"], ["closed", "Closed"],
      ]),
      field("task", "priority", "Priority", "integer"),
      field("task", "assigned_to", "Assigned To", "reference", false, null, [], "user"),
    ],
  },
  {
    name: "incident",
    label: "Incident",
    plural_label: "Incidents",
    description: "Unplanned interruption or reduction in service",
    parent_table: "task",
    is_extendable: true,
    fields: [
      field("incident", "caller_id", "Caller", "reference", true, null, [], "user"),
      field("incident", "impact", "Impact", "integer"),
      field("incident", "urgency", "Urgency", "integer"),
    ],
  },
  {
    name: "problem",
    label: "Problem",
    plural_label: "Problems",
    description: "Underlying cause of one or more incidents",
    parent_table: "task",
    is_extendable: true,
    fields: [field("problem", "root_cause", "Root Cause", "string")],
  },
  {
    name: "change_request",
    label: "Change Request",
    plural_label: "Change Requests",
    description: "Planned change to a service or configuration",
    parent_table: "task",
    is_extendable: true,
    fields: [
      field("change_request", "risk", "Risk", "choice", false, null, [
        ["low", "Low"], ["moderate", "Moderate"], ["high", "High"],
      ]),
      field("change_request", "planned_start", "Planned Start", "datetime"),
      field("change_request", "planned_end", "Planned End", "datetime"),
    ],
  },
  {
    name: "user",
    label: "User",
    plural_label: "Users",
    description: "Platform user identity",
    parent_table: null,
    is_extendable: true,
    fields: [field("user", "name", "Name", "string", true)],
  },
  {
    name: "cmdb_ci",
    label: "Configuration Item",
    plural_label: "Configuration Items",
    description: "Managed configuration item",
    parent_table: null,
    is_extendable: true,
    fields: [
      field("cmdb_ci", "name", "Name", "string", true),
      field("cmdb_ci", "ci_class", "Class", "string", true),
      field("cmdb_ci", "operational_status", "Operational Status", "choice", false, null, [
        ["installed", "Installed"], ["operational", "Operational"], ["retired", "Retired"],
      ]),
    ],
  },
  {
    name: "cmdb_rel_ci",
    label: "CI Relationship",
    plural_label: "CI Relationships",
    description: "Directed relationship between configuration items",
    parent_table: null,
    is_extendable: true,
    fields: [
      field("cmdb_rel_ci", "parent", "Parent CI", "reference", true, null, [], "cmdb_ci"),
      field("cmdb_rel_ci", "child", "Child CI", "reference", true, null, [], "cmdb_ci"),
      field("cmdb_rel_ci", "type", "Relationship Type", "string", true),
    ],
  },
  {
    name: "knowledge",
    label: "Knowledge Article",
    plural_label: "Knowledge Articles",
    description: "Searchable knowledge content",
    parent_table: null,
    is_extendable: true,
    fields: [
      field("knowledge", "title", "Title", "string", true),
      field("knowledge", "text", "Text", "string", true),
    ],
  },
  {
    name: "alert",
    label: "Alert",
    plural_label: "Alerts",
    description: "Operational signal requiring evaluation",
    parent_table: null,
    is_extendable: true,
    fields: [
      field("alert", "source", "Source", "string", true),
      field("alert", "severity", "Severity", "integer", true),
    ],
  },
];

function field(
  owner: string,
  name: string,
  label: string,
  fieldType: string,
  mandatory = false,
  maxLength: number | null = 255,
  options: string[][] = [],
  referenceTable: string | null = null,
): DemoField {
  return {
    sys_id: crypto.randomUUID(),
    owner_table: owner,
    name,
    label,
    field_type: fieldType,
    max_length: fieldType === "string" ? maxLength : null,
    mandatory,
    read_only: false,
    reference_table: referenceTable,
    default_value: null,
    choices: options.map(([value, choiceLabel]) => ({ value, label: choiceLabel })),
    ordinal: 10,
    is_active: true,
    is_custom: false,
    is_protected: true,
  };
}

function newId(): string {
  return crypto.randomUUID();
}

function initialState(): DemoState {
  const now = new Date().toISOString();
  const admin: DemoUser = {
    sys_id: ADMIN_ID,
    username: "demo",
    display_name: "Demo Administrator",
    email: null,
    active: true,
    roles: ["platform_admin"],
  };
  const state: DemoState = {
    tables: DATABASES.map((table) => ({
      ...table,
      description: table.description,
      is_active: true,
      fields: table.fields,
    })),
    records: {},
    users: [admin],
    groups: [
      { sys_id: newId(), name: "service_desk", description: "Service desk agents", active: true, members: [], roles: ["incident_agent"] },
      { sys_id: newId(), name: "data_stewards", description: "Users approved to import and maintain data", active: true, members: [], roles: ["data_importer"] },
    ],
    acls: [],
  };
  const examples: Record<string, Record<string, unknown>[]> = {
    task: [
      { number: "TASK-DEMO-001", short_description: "Review nightly backup status", description: "Confirm the latest backup completed successfully.", state: "new", priority: 2 },
      { number: "TASK-DEMO-002", short_description: "Rotate application credentials", description: "Coordinate credential rotation with the service owner.", state: "in_progress", priority: 3 },
    ],
    incident: [
      { number: "INC-DEMO-001", short_description: "Customer portal response times elevated", description: "Several users report slow page loads.", state: "in_progress", priority: 2, caller_id: "Demo User", impact: 2, urgency: 2 },
      { number: "INC-DEMO-002", short_description: "Scheduled report did not arrive", description: "Investigate the overnight report delivery.", state: "new", priority: 3, caller_id: "Demo User", impact: 3, urgency: 2 },
    ],
    problem: [
      { number: "PRB-DEMO-001", short_description: "Intermittent portal latency", description: "Investigate repeated response-time spikes.", state: "in_progress", priority: 2, root_cause: "Database connection pool saturation" },
    ],
    change_request: [
      { number: "CHG-DEMO-001", short_description: "Upgrade customer portal runtime", description: "Deploy the supported runtime update.", state: "new", priority: 2, risk: "moderate" },
    ],
    cmdb_ci: [
      { name: "Customer Portal", ci_class: "application", operational_status: "operational" },
      { name: "PostgreSQL Cluster", ci_class: "database", operational_status: "installed" },
      { name: "Web Node 01", ci_class: "server", operational_status: "operational" },
    ],
    knowledge: [
      { title: "Restarting the customer portal", text: "Confirm no deployment is active before restarting the service." },
      { title: "Checking a failed backup", text: "Review the latest job output before retrying the backup." },
    ],
    alert: [
      { source: "demo-monitoring", severity: 2 },
      { source: "demo-capacity-check", severity: 3 },
    ],
  };
  for (const [tableName, rows] of Object.entries(examples)) {
    state.records[tableName] = rows.map((data) => ({
      sys_id: newId(),
      data,
      sys_created_on: now,
      sys_created_by: ADMIN_ID,
      sys_updated_on: now,
      sys_updated_by: ADMIN_ID,
      sys_mod_count: 0,
    }));
  }
  state.records.user = [{
    sys_id: "demo-user-record",
    data: { name: "Demo User" },
    sys_created_on: now,
    sys_created_by: ADMIN_ID,
    sys_updated_on: now,
    sys_updated_by: ADMIN_ID,
    sys_mod_count: 0,
  }];
  return state;
}

let databasePromise: Promise<IDBDatabase> | null = null;
let requestQueue: Promise<void> = Promise.resolve();

function openDatabase(): Promise<IDBDatabase> {
  if (!("indexedDB" in window)) {
    return Promise.reject(new Error("This browser does not support persistent demo storage."));
  }
  if (databasePromise) return databasePromise;
  databasePromise = new Promise((resolve, reject) => {
    const request = window.indexedDB.open(DATABASE_NAME, DATABASE_VERSION);
    request.onupgradeneeded = () => {
      if (!request.result.objectStoreNames.contains(STORE_NAME)) {
        request.result.createObjectStore(STORE_NAME, { keyPath: "id" });
      }
    };
    request.onsuccess = () => {
      request.result.onversionchange = () => {
        request.result.close();
        databasePromise = null;
      };
      resolve(request.result);
    };
    request.onerror = () => {
      databasePromise = null;
      reject(request.error ?? new Error("Could not open demo storage."));
    };
  });
  return databasePromise;
}

async function loadState(): Promise<DemoState> {
  const database = await openDatabase();
  const transaction = database.transaction(STORE_NAME, "readonly");
  const request = transaction.objectStore(STORE_NAME).get(STATE_KEY);
  const stored = await new Promise<DemoState | undefined>((resolve, reject) => {
    request.onsuccess = () => resolve(request.result?.state as DemoState | undefined);
    request.onerror = () => reject(request.error ?? new Error("Could not read demo storage."));
  });
  return stored ?? initialState();
}

async function saveState(state: DemoState): Promise<void> {
  const database = await openDatabase();
  const transaction = database.transaction(STORE_NAME, "readwrite");
  const complete = new Promise<void>((resolve, reject) => {
    transaction.oncomplete = () => resolve();
    transaction.onabort = () => reject(transaction.error ?? new Error("Demo storage transaction was aborted."));
    transaction.onerror = () => reject(transaction.error ?? new Error("Demo storage transaction failed."));
  });
  transaction.objectStore(STORE_NAME).put({ id: STATE_KEY, state });
  await complete;
}

function tableFor(state: DemoState, name: string): DemoTable {
  const table = state.tables.find((candidate) => candidate.name === name && candidate.is_active);
  if (!table) throw new Error(`Table "${name}" was not found.`);
  return table;
}

function allFields(state: DemoState, tableName: string, includeArchived = false): DemoField[] {
  const table = tableFor(state, tableName);
  const inherited = table.parent_table ? allFields(state, table.parent_table, includeArchived) : [];
  return [...inherited, ...table.fields.filter((item) => includeArchived || item.is_active)];
}

function tableList(state: DemoState) {
  return state.tables.filter((table) => table.is_active).map((table) => ({
    name: table.name,
    label: table.label,
    plural_label: table.plural_label,
    description: table.description,
    can_create: true,
    can_read: true,
  }));
}

function adminTableList(state: DemoState) {
  return state.tables.filter((table) => table.is_active).map((table) => ({
    name: table.name,
    label: table.label,
    plural_label: table.plural_label,
    description: table.description,
    parent_table: table.parent_table,
    is_extendable: table.is_extendable,
  }));
}

function tableSchema(state: DemoState, tableName: string) {
  const table = tableFor(state, tableName);
  return {
    name: table.name,
    label: table.label,
    plural_label: table.plural_label,
    description: table.description,
    fields: allFields(state, tableName).map((item) => ({
      ...item,
      can_create: !item.read_only,
      can_read: true,
      can_update: !item.read_only,
    })),
    can_create: true,
    can_read: true,
    can_update: true,
    can_delete: true,
  };
}

function recordFor(data: Record<string, unknown>): DemoRecord {
  const now = new Date().toISOString();
  return {
    sys_id: newId(),
    data,
    sys_created_on: now,
    sys_created_by: ADMIN_ID,
    sys_updated_on: now,
    sys_updated_by: ADMIN_ID,
    sys_mod_count: 0,
  };
}

function parseCsv(text: string): string[][] {
  const rows: string[][] = [];
  let row: string[] = [];
  let value = "";
  let quoted = false;
  for (let index = 0; index < text.length; index += 1) {
    const character = text[index];
    if (quoted) {
      if (character === '"' && text[index + 1] === '"') {
        value += '"';
        index += 1;
      } else if (character === '"') {
        quoted = false;
      } else {
        value += character;
      }
    } else if (character === '"' && value === "") {
      quoted = true;
    } else if (character === ",") {
      row.push(value);
      value = "";
    } else if (character === "\n") {
      row.push(value.replace(/\r$/, ""));
      rows.push(row);
      row = [];
      value = "";
    } else {
      value += character;
    }
  }
  if (quoted) throw new Error("CSV contains an unclosed quoted field.");
  if (value || row.length) {
    row.push(value.replace(/\r$/, ""));
    rows.push(row);
  }
  return rows.filter((item) => item.some((cell) => cell !== ""));
}

function createCsvRecords(state: DemoState, tableName: string, csv: string) {
  const fields = allFields(state, tableName);
  const rows = parseCsv(csv);
  if (!rows.length) throw new Error("CSV must include a header row.");
  const headers = rows[0].map((header) => header.trim());
  if (new Set(headers).size !== headers.length || headers.some((header) =>
    !fields.some((item) => item.name === header && !item.read_only),
  )) {
    throw new Error("CSV contains duplicate, unknown, or read-only field headers.");
  }
  if (rows.length - 1 > 1000) throw new Error("CSV files may contain at most 1,000 data rows.");
  const records = rows.slice(1).map((cells, rowIndex) => {
    if (cells.length !== headers.length) throw new Error(`CSV row ${rowIndex + 2} has the wrong number of columns.`);
    const data: Record<string, unknown> = {};
    for (let index = 0; index < headers.length; index += 1) {
      const fieldInfo = fields.find((item) => item.name === headers[index])!;
      const value = cells[index];
      if (value === "" && fieldInfo.mandatory) throw new Error(`CSV row ${rowIndex + 2}: ${fieldInfo.label} is required.`);
      if (value === "") continue;
      if (fieldInfo.field_type === "integer" || fieldInfo.field_type === "decimal") {
        const number = Number(value);
        if (!Number.isFinite(number)) throw new Error(`CSV row ${rowIndex + 2}: ${fieldInfo.label} must be a number.`);
        data[headers[index]] = number;
      } else if (fieldInfo.field_type === "boolean") {
        if (!["true", "false"].includes(value.toLowerCase())) throw new Error(`CSV row ${rowIndex + 2}: ${fieldInfo.label} must be true or false.`);
        data[headers[index]] = value.toLowerCase() === "true";
      } else {
        data[headers[index]] = value;
      }
    }
    for (const fieldInfo of fields) {
      if (fieldInfo.mandatory && data[fieldInfo.name] === undefined) {
        throw new Error(`CSV row ${rowIndex + 2}: ${fieldInfo.label} is required.`);
      }
    }
    return recordFor(data);
  });
  state.records[tableName] ??= [];
  state.records[tableName].unshift(...records.reverse());
  return { imported: records.length, sys_ids: records.map((record) => record.sys_id) };
}

function requestBody(body?: string): Record<string, unknown> {
  if (!body) return {};
  const parsed: unknown = JSON.parse(body);
  if (parsed === null || Array.isArray(parsed) || typeof parsed !== "object") {
    throw new Error("Request body must be a JSON object.");
  }
  return parsed as Record<string, unknown>;
}

function stringValue(body: Record<string, unknown>, key: string, fallback = ""): string {
  const value = body[key];
  if (value === undefined) return fallback;
  if (typeof value !== "string") throw new Error(`"${key}" must be a string.`);
  return value;
}

function requiredText(body: Record<string, unknown>, key: string): string {
  const value = stringValue(body, key).trim();
  if (!value) throw new Error(`"${key}" is required.`);
  return value;
}

function nextField(body: Record<string, unknown>, owner: string, ordinal: number): DemoField {
  const fieldType = requiredText(body, "field_type");
  const validTypes = ["string", "integer", "decimal", "boolean", "uuid", "reference", "choice", "datetime", "date", "json", "journal"];
  if (!validTypes.includes(fieldType)) throw new Error(`Unsupported field type "${fieldType}".`);
  const fieldName = requiredText(body, "name");
  if (!/^[a-z][a-z0-9_]{1,62}$/.test(fieldName)) throw new Error("Field names must use lowercase letters, numbers, and underscores.");
  const choices = Array.isArray(body.choices) ? body.choices as DemoChoice[] : [];
  return {
    sys_id: newId(),
    owner_table: owner,
    name: fieldName,
    label: requiredText(body, "label"),
    field_type: fieldType,
    max_length: typeof body.max_length === "number" ? body.max_length : null,
    mandatory: body.mandatory === true,
    read_only: body.read_only === true,
    reference_table: typeof body.reference_table === "string" ? body.reference_table : null,
    default_value: null,
    choices,
    ordinal,
    is_active: true,
    is_custom: true,
    is_protected: body.is_protected === true,
  };
}

function requestPath(path: string): string[] {
  return path.split("/").filter(Boolean).map((part) => decodeURIComponent(part));
}

function findRecord(state: DemoState, tableName: string, recordId: string): DemoRecord {
  const record = (state.records[tableName] ?? []).find((item) => item.sys_id === recordId);
  if (!record) throw new Error(`Record "${recordId}" was not found.`);
  return record;
}

function validateLifecycleTransition(tableName: string, oldData: Record<string, unknown>, newData: Record<string, unknown>): void {
  if (!["task", "incident", "problem", "change_request"].includes(tableName)) return;
  const oldState = typeof oldData.state === "string" ? oldData.state : null;
  const newState = typeof newData.state === "string" ? newData.state : null;
  if (!newState || oldState === newState) return;
  if (!oldState) {
    if (newState !== "new") throw new Error("A new lifecycle record must start in 'new'.");
    return;
  }
  const allowed =
    oldState === "new" ? ["in_progress", "on_hold", "resolved", "closed"].includes(newState)
      : oldState === "in_progress" ? ["on_hold", "resolved", "closed"].includes(newState)
      : oldState === "on_hold" ? ["in_progress", "resolved", "closed"].includes(newState)
      : oldState === "resolved" ? ["in_progress", "closed"].includes(newState)
      : false;
  if (!allowed) throw new Error(`Invalid lifecycle state transition from '${oldState}' to '${newState}'.`);
}

function handleRequest(
  state: DemoState,
  method: string,
  path: string,
  body?: string,
  query?: string,
): unknown {
  const parts = requestPath(path);
  const isCsvImport = parts[2] === "tables" && parts[4] === "import" && parts[5] === "csv";
  const input = isCsvImport ? {} : requestBody(body);
  if (method === "POST" && path === "/api/v1/auth/login") {
    return { access_token: "browser-demo-session", user: { sys_id: ADMIN_ID, display_name: "Demo Administrator" } };
  }
  if (method === "GET" && path === "/api/v1/tables") return tableList(state);
  if (parts[0] !== "api" || parts[1] !== "v1") throw new Error("Unsupported demo API path.");

  if (parts[2] === "tables" && parts[4] === "schema" && method === "GET") {
    return tableSchema(state, parts[3]);
  }
  if (parts[2] === "tables" && parts[4] === "records" && parts[5] === "page" && method === "GET") {
    tableFor(state, parts[3]);
    const params = new URLSearchParams(query);
    const limit = Math.min(500, Math.max(1, Number(params.get("limit") ?? 100)));
    const offset = Math.max(0, Number(params.get("offset") ?? 0));
    const records = [...(state.records[parts[3]] ?? [])];
    const sortBy = params.get("sort_by");
    const sortDirection = params.get("sort_direction") === "desc" ? -1 : 1;
    if (sortBy) records.sort((left, right) => String(left.data[sortBy] ?? "").localeCompare(String(right.data[sortBy] ?? ""), undefined, { numeric: true }) * sortDirection);
    return {
      records: records.slice(offset, offset + limit),
      next_offset: offset + limit < records.length ? offset + limit : null,
    };
  }
  if (parts[2] === "tables" && parts[4] === "records" && parts.length === 5 && method === "POST") {
    const table = tableFor(state, parts[3]);
    const fields = allFields(state, parts[3]);
    for (const fieldInfo of fields) {
      if (fieldInfo.mandatory && (input[fieldInfo.name] === undefined || input[fieldInfo.name] === "")) {
        throw new Error(`${fieldInfo.label} is required.`);
      }
    }
    const record = recordFor(input);
    state.records[table.name] ??= [];
    state.records[table.name].unshift(record);
    return record;
  }
  if (parts[2] === "tables" && parts[4] === "records" && parts.length === 6) {
    const record = findRecord(state, parts[3], parts[5]);
    if (method === "PATCH") {
      const fieldNames = new Set(allFields(state, parts[3]).filter((item) => !item.read_only).map((item) => item.name));
      for (const key of Object.keys(input)) {
        if (!fieldNames.has(key)) throw new Error(`Field "${key}" is not updateable.`);
      }
      validateLifecycleTransition(parts[3], record.data, { ...record.data, ...input });
      record.data = { ...record.data, ...input };
      record.sys_updated_on = new Date().toISOString();
      record.sys_updated_by = ADMIN_ID;
      record.sys_mod_count += 1;
      return record;
    }
    if (method === "DELETE") {
      state.records[parts[3]] = state.records[parts[3]].filter((item) => item.sys_id !== record.sys_id);
      return undefined;
    }
  }
  if (parts[2] === "tables" && parts[4] === "import" && parts[5] === "csv" && method === "POST") {
    if ((body ?? "").length > 1_048_576) throw new Error("CSV files must be no larger than 1 MiB.");
    return createCsvRecords(state, parts[3], body ?? "");
  }
  if (parts[2] === "admin") {
    if (method === "GET" && parts[3] === "roles") {
      return [
        ["platform_admin", "Full administrative access to the platform"],
        ["incident_agent", "Create and manage task and incident records"],
        ["knowledge_manager", "Manage knowledge articles"],
        ["data_importer", "Import records into approved tables"],
      ].map(([name, description]) => ({ sys_id: name, name, description }));
    }
    if (method === "GET" && parts[3] === "users") {
      return state.users.map(({ roles: _roles, ...user }) => user);
    }
    if (method === "GET" && parts[3] === "groups") {
      return state.groups.map(({ members: _members, roles: _roles, ...group }) => group);
    }
    if (method === "GET" && parts[3] === "acls") {
      return state.acls.map((acl) => ({ ...acl }));
    }
    if (method === "GET" && parts[3] === "tables" && parts.length === 4) return adminTableList(state);
    if (method === "POST" && parts[3] === "tables" && parts.length === 4) {
      const name = requiredText(input, "name");
      if (!/^[a-z][a-z0-9_]{1,62}$/.test(name)) throw new Error("Table names must use lowercase letters, numbers, and underscores.");
      if (state.tables.some((table) => table.name === name)) throw new Error(`Table "${name}" already exists.`);
      const parent = typeof input.parent_table === "string" ? input.parent_table : null;
      if (parent) {
        const parentTable = tableFor(state, parent);
        if (!parentTable.is_extendable) throw new Error(`Table "${parent}" cannot be extended.`);
      }
      const created: DemoTable = {
        name,
        label: requiredText(input, "label"),
        plural_label: requiredText(input, "plural_label"),
        description: stringValue(input, "description"),
        parent_table: parent,
        is_extendable: input.is_extendable !== false,
        is_active: true,
        fields: [],
      };
      if (!Array.isArray(input.fields) || input.fields.length === 0) throw new Error("A table must have at least one field.");
      for (let index = 0; index < input.fields.length; index += 1) {
        const fieldInput = input.fields[index] as Record<string, unknown>;
        const createdField = nextField(fieldInput, name, (index + 1) * 10);
        const inheritedFields = parent ? allFields(state, parent) : [];
        if ([...inheritedFields, ...created.fields].some((item) => item.name === createdField.name)) {
          throw new Error(`Field "${createdField.name}" already exists.`);
        }
        created.fields.push(createdField);
      }
      state.tables.push(created);
      state.records[name] = [];
      return { name };
    }
    if (parts[3] === "tables" && parts[5] === "fields") {
      const table = tableFor(state, parts[4]);
      if (method === "GET" && parts.length === 6) {
        return allFields(state, table.name, true).map(({ default_value: _value, choices: _choices, ...item }) => item);
      }
      if (method === "POST" && parts.length === 6) {
        const existingFields = allFields(state, table.name);
        const createdField = nextField(input, table.name, (existingFields.length + 1) * 10);
        if (existingFields.some((item) => item.name === createdField.name)) throw new Error(`Field "${createdField.name}" already exists.`);
        table.fields.push(createdField);
        return { sys_id: createdField.sys_id };
      }
      if (parts.length >= 7) {
        const fieldName = parts[6];
        const target = table.fields.find((item) => item.name === fieldName);
        if (!target || !target.is_custom) throw new Error("Built-in or unknown fields cannot be changed in the demo.");
        if (parts[7] === "restore" && method === "POST") {
          target.is_active = true;
          return undefined;
        }
        if (method === "PATCH") {
          target.is_protected = input.is_protected === true;
          return undefined;
        }
        if (method === "DELETE") {
          if (target.is_protected) throw new Error("Field is protected; remove its protection before archiving.");
          target.is_active = false;
          return undefined;
        }
      }
    }
    if (method === "POST" && parts[3] === "users") {
      const username = requiredText(input, "username");
      if (state.users.some((user) => user.username === username)) throw new Error("That username already exists.");
      const roles = Array.isArray(input.roles) ? input.roles.filter((role): role is string => typeof role === "string") : [];
      const user: DemoUser = {
        sys_id: newId(),
        username,
        display_name: requiredText(input, "display_name"),
        email: typeof input.email === "string" ? input.email : null,
        active: true,
        roles,
      };
      state.users.push(user);
      return { sys_id: user.sys_id };
    }
    if (method === "POST" && parts[3] === "groups" && parts.length === 4) {
      const name = requiredText(input, "name");
      if (state.groups.some((group) => group.name === name)) throw new Error("That group already exists.");
      const group: DemoGroup = {
        sys_id: newId(),
        name,
        description: stringValue(input, "description"),
        active: true,
        members: [],
        roles: [],
      };
      state.groups.push(group);
      return { sys_id: group.sys_id };
    }
    if (method === "POST" && parts[3] === "groups" && parts[5] === "members") {
      const group = state.groups.find((item) => item.sys_id === parts[4]);
      if (!group || !state.users.some((user) => user.sys_id === input.user_id)) throw new Error("Group or user was not found.");
      if (!group.members.includes(String(input.user_id))) group.members.push(String(input.user_id));
      return undefined;
    }
    if (method === "POST" && parts[3] === "groups" && parts[5] === "roles") {
      const group = state.groups.find((item) => item.sys_id === parts[4]);
      if (!group) throw new Error("Group was not found.");
      const role = requiredText(input, "role_name");
      if (!group.roles.includes(role)) group.roles.push(role);
      return undefined;
    }
    if (method === "POST" && parts[3] === "acls") {
      const acl: DemoAcl = {
        sys_id: newId(),
        table_name: requiredText(input, "table_name"),
        field_name: typeof input.field_name === "string" ? input.field_name : null,
        operation: requiredText(input, "operation"),
        effect: requiredText(input, "effect"),
        role_name: typeof input.role_name === "string" ? input.role_name : null,
        group_name: typeof input.group_id === "string"
          ? state.groups.find((group) => group.sys_id === input.group_id)?.name ?? null
          : null,
        condition: input.condition !== null && typeof input.condition === "object"
          ? input.condition as Record<string, unknown>
          : {},
      };
      state.acls.push(acl);
      return { sys_id: acl.sys_id };
    }
  }
  throw new Error(`The demo does not implement ${method} ${path}.`);
}

export async function browserDemoRequest<T>(
  method: string,
  path: string,
  body?: string,
  query?: string,
): Promise<T | undefined> {
  let result: unknown;
  const execute = async () => {
    const state = await loadState();
    result = handleRequest(state, method, path, body, query);
    await saveState(state);
  };
  const operation = requestQueue.then(execute, execute);
  requestQueue = operation.then(() => undefined, () => undefined);
  await operation;
  return result as T | undefined;
}

export function browserDemoHealth() {
  return { status: "ok", database: "ok" } as const;
}
