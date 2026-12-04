import { useEffect, useRef, useState, type FormEvent, type KeyboardEvent, type ReactNode } from "react";
import { invoke, isTauri } from "@tauri-apps/api/core";
import explodexLogo from "./assets/explodex.svg";
import {
  addPendingMutation,
  cacheResponse,
  countPendingMutationsForEndpoint,
  listPendingMutations,
  readCachedResponse,
  removePendingMutation,
  updatePendingMutationError,
  type PendingMutation,
  type PendingRecordView,
} from "./browserOffline";
import { browserDemoHealth, browserDemoRequest } from "./browserDemo";
import { getSampleCsv } from "./sampleData";
import "./App.css";

type ApiHealth = {
  status: "ok" | "degraded";
  database: "ok" | "unavailable";
};

type ApiResponse = { status: number; body: string };
type ApiUser = { sys_id: string; display_name: string; roles: string[] };
type TableView = {
  name: string;
  label: string;
  plural_label: string;
  description: string;
  can_create: boolean;
  can_read: boolean;
};
type TableAdminView = {
  name: string;
  label: string;
  plural_label: string;
  description: string;
  parent_table: string | null;
  is_extendable: boolean;
};
type TableFieldDefinition = {
  name: string;
  label: string;
  field_type: string;
  max_length: number | null;
  mandatory: boolean;
  read_only: boolean;
  reference_table: string | null;
  is_protected?: boolean;
  choices: { value: string; label: string }[];
};
type AdminField = {
  sys_id: string;
  owner_table: string;
  name: string;
  label: string;
  field_type: string;
  max_length: number | null;
  mandatory: boolean;
  read_only: boolean;
  reference_table: string | null;
  ordinal: number;
  is_active: boolean;
  is_custom: boolean;
  is_protected: boolean;
};
type AdminFieldDefinition = TableFieldDefinition & { is_protected: boolean };
type TableDefinition = {
  name: string;
  label: string;
  plural_label: string;
  description: string;
  parent_table: string | null;
  is_extendable: boolean;
  fields: TableFieldDefinition[];
};
type TableFieldDraft = {
  name: string;
  label: string;
  field_type: string;
  max_length: string;
  mandatory: boolean;
  read_only: boolean;
  is_protected: boolean;
  reference_table: string;
  choices: string;
};
type SortDirection = "asc" | "desc";
type RecordSort = { field: string; direction: SortDirection } | null;
type Field = {
  name: string;
  label: string;
  field_type: string;
  max_length: number | null;
  mandatory: boolean;
  read_only: boolean;
  default_value: unknown;
  reference_table: string | null;
  choices: { value: string; label: string }[];
  can_create: boolean;
  can_read: boolean;
  can_update: boolean;
};
type TableSchema = {
  name: string;
  label: string;
  plural_label: string;
  description: string;
  fields: Field[];
  can_create: boolean;
  can_read: boolean;
  can_update: boolean;
  can_delete: boolean;
};
type RecordView = PendingRecordView;
type RecordPage = { records: RecordView[]; next_offset: number | null };
type Role = { sys_id: string; name: string; description: string };
type AdminUser = {
  sys_id: string;
  username: string;
  display_name: string;
  email: string | null;
  active: boolean;
};
type Group = {
  sys_id: string;
  name: string;
  description: string;
  active: boolean;
};
type Acl = {
  sys_id: string;
  table_name: string;
  field_name: string | null;
  operation: string;
  effect: string;
  role_name: string | null;
  group_name: string | null;
  condition: Record<string, unknown>;
};
type LoginResponse = { access_token: string; user: { sys_id: string; display_name: string } };
type ImportResult = { imported: number; sys_ids: string[] };
type Page = "overview" | "data" | "access";

const DEFAULT_API_URL = "http://127.0.0.1:8080";
const DEMO_API_URL = "demo://indexeddb";
const RECORDS_PER_PAGE = 100;
const RECORDS_VIEWPORT_HEIGHT = 430;
const RECORDS_HEADER_HEIGHT = 32;
const RECORD_ROW_HEIGHT = 60;
const RECORDS_OVERSCAN = 5;

type Theme = "light" | "dark";

async function apiRequest<T>(
  apiUrl: string,
  method: string,
  path: string,
  token?: string,
  body?: string,
  contentType?: string,
  query?: string,
  cacheScope?: string,
  onCacheFallback?: () => void,
  idempotencyKey?: string,
): Promise<T | undefined> {
  if (apiUrl === DEMO_API_URL) {
    return browserDemoRequest<T>(method, path, body, query);
  }
  const cachePath = query ? `${path}?${query}` : path;
  if (isTauri()) {
    const response = await invoke<ApiResponse>("request_api", {
      apiUrl,
      method,
      path,
      query: query ?? null,
      token: token ?? null,
      body: body ?? null,
      contentType: contentType ?? null,
      idempotencyKey: idempotencyKey ?? null,
    });
    return parseApiResponse<T>(response.status, response.body);
  }

  const url = browserApiUrl(apiUrl, path, query);
  const headers = new Headers();
  if (token) headers.set("Authorization", `Bearer ${token}`);
  if (body !== undefined) headers.set("Content-Type", contentType ?? "application/json");
  if (idempotencyKey) headers.set("Idempotency-Key", idempotencyKey);
  let response: Response;
  try {
    response = await fetch(url, {
      method,
      headers,
      body,
      credentials: "omit",
      redirect: "error",
    });
  } catch {
    return readOfflineResponse<T>(apiUrl, method, cachePath, cacheScope, onCacheFallback);
  }

  let responseBody: string;
  try {
    responseBody = await response.text();
  } catch {
    return readOfflineResponse<T>(apiUrl, method, cachePath, cacheScope, onCacheFallback);
  }
  const result = parseApiResponse<T>(response.status, responseBody);
  if (method === "GET" && cacheScope) {
    await cacheResponse(apiUrl, cacheScope, cachePath, responseBody);
  }
  return result;
}

function parseApiResponse<T>(status: number, body: string): T | undefined {
  if (status < 200 || status >= 300) {
    let message = `The API returned HTTP ${status}.`;
    try {
      const payload = JSON.parse(body) as { error?: string };
      message = payload.error || message;
    } catch {
      if (body) message = body;
    }
    throw new ApiHttpError(status, message);
  }
  if (!body) return undefined;
  return JSON.parse(body) as T;
}

class ApiNetworkError extends Error {
  constructor() {
    super("Could not reach the API. Check the connection and API endpoint.");
    this.name = "ApiNetworkError";
  }
}

class ApiHttpError extends Error {
  constructor(
    readonly status: number,
    message: string,
  ) {
    super(message);
    this.name = "ApiHttpError";
  }
}

function apiOrigin(apiUrl: string): URL {
  let url: URL;
  try {
    url = new URL(apiUrl.trim());
  } catch {
    throw new Error("Enter a valid API base URL.");
  }
  if (
    !["http:", "https:"].includes(url.protocol)
    || !url.hostname
    || url.username
    || url.password
    || !["", "/"].includes(url.pathname)
    || url.search
    || url.hash
  ) {
    throw new Error("Use an HTTP(S) API origin without credentials, path, query, or fragment.");
  }
  return new URL(url.origin);
}

function browserApiUrl(apiUrl: string, path: string, query?: string): URL {
  if (
    !path.startsWith("/api/v1/")
    || path.includes("..")
    || path.includes("?")
    || path.includes("#")
    || path.includes("\\")
  ) {
    throw new Error("API requests must use a versioned API path.");
  }
  const url = new URL(path, apiOrigin(apiUrl));
  url.search = query ?? "";
  return url;
}

async function readOfflineResponse<T>(
  apiUrl: string,
  method: string,
  cachePath: string,
  cacheScope?: string,
  onCacheFallback?: () => void,
): Promise<T | undefined> {
  if (method === "GET" && cacheScope) {
    const cached = await readCachedResponse<T>(apiUrl, cacheScope, cachePath);
    if (cached !== undefined) {
      onCacheFallback?.();
      return cached;
    }
  }
  throw new ApiNetworkError();
}

async function checkApiHealth(apiUrl: string): Promise<ApiHealth> {
  if (apiUrl === DEMO_API_URL) return browserDemoHealth();
  if (isTauri()) return invoke<ApiHealth>("check_api", { apiUrl });
  let response: Response;
  try {
    response = await fetch(new URL("/health", apiOrigin(apiUrl)), {
      credentials: "omit",
      redirect: "error",
    });
  } catch {
    throw new ApiNetworkError();
  }
  if (!response.ok) throw new Error(`The API returned HTTP ${response.status}.`);
  let health: unknown;
  try {
    health = await response.json() as unknown;
  } catch {
    throw new Error("The API returned an invalid health response.");
  }
  if (
    typeof health !== "object"
    || health === null
    || !("status" in health)
    || !("database" in health)
    || !["ok", "degraded"].includes(String(health.status))
    || !["ok", "unavailable"].includes(String(health.database))
  ) {
    throw new Error("The API returned an invalid health response.");
  }
  return health as ApiHealth;
}

function applyPendingRecordChanges(
  records: RecordView[],
  mutations: PendingMutation[],
  tableName: string,
): RecordView[] {
  const collectionPath = `/api/v1/tables/${encodeURIComponent(tableName)}/records`;
  let visibleRecords = [...records];
  for (const mutation of mutations) {
    if (mutation.method === "DELETE" && mutation.path.startsWith(`${collectionPath}/`)) {
      const recordId = decodeURIComponent(mutation.path.slice(collectionPath.length + 1));
      visibleRecords = visibleRecords.filter((record) => record.sys_id !== recordId);
      continue;
    }
    if (mutation.path === collectionPath && mutation.method === "POST" && mutation.localRecord) {
      if (!visibleRecords.some((record) => record.sys_id === mutation.localRecord?.sys_id)) {
        visibleRecords.unshift(mutation.localRecord);
      }
      continue;
    }
    if (mutation.method !== "PATCH" || !mutation.path.startsWith(`${collectionPath}/`)) continue;
    const recordId = decodeURIComponent(mutation.path.slice(collectionPath.length + 1));
    const patch = JSON.parse(mutation.body) as Record<string, unknown>;
    visibleRecords = visibleRecords.map((record) => record.sys_id === recordId
      ? {
          ...record,
          data: { ...record.data, ...patch },
          sys_updated_on: new Date(mutation.createdAt).toISOString(),
          sys_mod_count: record.sys_mod_count + 1,
          is_pending: true,
        }
      : record);
  }
  return visibleRecords.map((record) => mutations.some((mutation) =>
    (mutation.method === "POST" && mutation.path === collectionPath
      && mutation.localRecord?.sys_id === record.sys_id)
    || (mutation.method === "PATCH"
      && mutation.path.startsWith(`${collectionPath}/`)
      && mutation.path.endsWith(`/${record.sys_id}`)),
  ) ? { ...record, is_pending: true } : record);
}

function messageFrom(reason: unknown): string {
  return reason instanceof Error ? reason.message : String(reason);
}

function tableFieldDefinition(field: TableFieldDraft): AdminFieldDefinition {
  return {
    name: field.name.trim(),
    label: field.label.trim(),
    field_type: field.field_type,
    max_length: field.max_length.trim() ? Number(field.max_length) : null,
    mandatory: field.mandatory,
    read_only: field.read_only,
    is_protected: field.is_protected,
    reference_table: field.field_type === "reference" ? field.reference_table || null : null,
    choices: field.field_type === "choice"
      ? field.choices.split(/\r?\n/).map((line) => line.trim()).filter(Boolean).map((line) => {
          const separator = line.indexOf("=");
          return separator < 0
            ? { value: line, label: line }
            : { value: line.slice(0, separator).trim(), label: line.slice(separator + 1).trim() };
        })
      : [],
  };
}

function App() {
  const [apiUrl, setApiUrl] = useState(DEFAULT_API_URL);
  const [localApiUrl, setLocalApiUrl] = useState<string | null>(null);
  const [customApiUrl, setCustomApiUrl] = useState("");
  const [isLocalEmbedded, setIsLocalEmbedded] = useState(true);
  const [setupRequired, setSetupRequired] = useState<boolean | null>(null);
  const [health, setHealth] = useState<ApiHealth | null>(null);
  const [token, setToken] = useState<string | null>(null);
  const [currentUser, setCurrentUser] = useState<ApiUser | null>(null);
  const [page, setPage] = useState<Page>(isTauri() ? "data" : "overview");
  const [error, setError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const [theme, setTheme] = useState<Theme>("light");
  const [themeLoaded, setThemeLoaded] = useState(false);
  const [isChecking, setIsChecking] = useState(false);
  const [isBusy, setIsBusy] = useState(false);
  const [isLoadingTable, setIsLoadingTable] = useState(false);
  const [username, setUsername] = useState("");
  const [password, setPassword] = useState("");
  const [bootstrapUsername, setBootstrapUsername] = useState("admin");
  const [bootstrapPassword, setBootstrapPassword] = useState("");
  const [bootstrapPasswordConfirm, setBootstrapPasswordConfirm] = useState("");
  const [tables, setTables] = useState<TableView[]>([]);
  const [adminTables, setAdminTables] = useState<TableAdminView[]>([]);
  const [selectedTable, setSelectedTable] = useState("");
  const [schema, setSchema] = useState<TableSchema | null>(null);
  const [records, setRecords] = useState<RecordView[]>([]);
  const [pendingWriteCount, setPendingWriteCount] = useState(0);
  const [isSyncingWrites, setIsSyncingWrites] = useState(false);
  const [recordPage, setRecordPage] = useState(0);
  const [recordPageOffsets, setRecordPageOffsets] = useState<number[]>([0]);
  const [nextRecordOffset, setNextRecordOffset] = useState<number | null>(null);
  const [recordSort, setRecordSort] = useState<RecordSort>(null);
  const [tableSearch, setTableSearch] = useState("");
  const [tableSearchOpen, setTableSearchOpen] = useState(false);
  const [formValues, setFormValues] = useState<Record<string, string>>({});
  const [roles, setRoles] = useState<Role[]>([]);
  const [users, setUsers] = useState<AdminUser[]>([]);
  const [groups, setGroups] = useState<Group[]>([]);
  const [acls, setAcls] = useState<Acl[]>([]);
  const [userForm, setUserForm] = useState({
    username: "",
    display_name: "",
    password: "",
    email: "",
    role: "",
  });
  const [groupForm, setGroupForm] = useState({ name: "", description: "" });
  const [memberForm, setMemberForm] = useState({ group_id: "", user_id: "" });
  const [groupRoleForm, setGroupRoleForm] = useState({
    group_id: "",
    role_name: "",
  });
  const [aclForm, setAclForm] = useState({
    table_name: "",
    field_name: "",
    operation: "read",
    effect: "allow",
    subject_type: "role",
    role_name: "",
    group_id: "",
    condition: "{}",
  });
  const replayingWrites = useRef(false);
  const endpointSelectionChanged = useRef(false);
  const tableSearchTerm = tableSearch.trim().toLowerCase().replace(/\.list$/, "");
  const tableSuggestions = tables
    .filter((table) =>
      !tableSearchTerm
      || table.name.includes(tableSearchTerm)
      || table.label.toLowerCase().includes(tableSearchTerm)
      || table.plural_label.toLowerCase().includes(tableSearchTerm),
    )
    .slice(0, 8);

  useEffect(() => {
    try {
      const savedTheme = window.localStorage.getItem("global-eod-incident-system.theme");
      if (savedTheme === "light" || savedTheme === "dark") setTheme(savedTheme);
    } catch (reason) {
      setError(`Could not load the saved theme: ${messageFrom(reason)}`);
    } finally {
      setThemeLoaded(true);
    }
  }, []);

  useEffect(() => {
    if (!themeLoaded) return;
    document.documentElement.dataset.theme = theme;
    try {
      window.localStorage.setItem("global-eod-incident-system.theme", theme);
    } catch (reason) {
      setError(`Could not save the theme preference: ${messageFrom(reason)}`);
    }
  }, [theme, themeLoaded]);

  useEffect(() => {
    let active = true;
    async function initializeLocalWorkspace() {
      try {
        if (!isTauri()) {
          let savedApiUrl = "";
          let savedApiMode = "";
          try {
            savedApiUrl = window.localStorage.getItem("global-eod-incident-system.api-url")?.trim() ?? "";
            savedApiMode = window.localStorage.getItem("global-eod-incident-system.api-mode") ?? "";
          } catch (reason) {
            setError(`Could not load the saved API endpoint: ${messageFrom(reason)}`);
          }
          const useSavedCustomEndpoint = savedApiMode === "custom" && Boolean(savedApiUrl);
          const selectedApiUrl = savedApiMode === "demo"
            ? DEMO_API_URL
            : useSavedCustomEndpoint ? savedApiUrl : window.location.origin;
          if (endpointSelectionChanged.current) return;
          setCustomApiUrl(useSavedCustomEndpoint ? savedApiUrl : "");
          setApiUrl(selectedApiUrl);
          setIsLocalEmbedded(false);
          setSetupRequired(false);
          setPage("overview");
          try {
            const queuedCount = await countPendingMutationsForEndpoint(selectedApiUrl);
            if (active && !endpointSelectionChanged.current) setPendingWriteCount(queuedCount);
          } catch (reason) {
            if (active) setError(`Could not restore saved offline writes: ${messageFrom(reason)}`);
          }
          try {
            const endpointHealth = await checkApiHealth(selectedApiUrl);
            if (active && !endpointSelectionChanged.current) setHealth(endpointHealth);
          } catch (reason) {
            if (active) setError(messageFrom(reason));
          }
          return;
        }

        const embeddedApiUrl = await invoke<string>("local_api_url");
        if (!active) return;
        setLocalApiUrl(embeddedApiUrl);
        let savedApiUrl = "";
        let savedApiMode = "";
        try {
          savedApiUrl = window.localStorage.getItem("global-eod-incident-system.api-url")?.trim() ?? "";
          savedApiMode = window.localStorage.getItem("global-eod-incident-system.api-mode") ?? "";
        } catch (reason) {
          setError(`Could not load the saved API endpoint: ${messageFrom(reason)}`);
        }
        const useEmbeddedApi = savedApiMode === "local"
          || (savedApiMode !== "custom" && (!savedApiUrl || savedApiUrl === embeddedApiUrl));
        const selectedApiUrl = useEmbeddedApi ? embeddedApiUrl : savedApiUrl;
        if (endpointSelectionChanged.current) return;
        setCustomApiUrl(useEmbeddedApi ? "" : savedApiUrl);
        setApiUrl(selectedApiUrl);
        setIsLocalEmbedded(useEmbeddedApi);
        setSetupRequired(useEmbeddedApi ? await invoke<boolean>("needs_admin_setup") : false);
        const endpointHealth = await checkApiHealth(selectedApiUrl);
        if (active && !endpointSelectionChanged.current) setHealth(endpointHealth);
      } catch (reason) {
        if (active && !endpointSelectionChanged.current) {
          setIsLocalEmbedded(false);
          setSetupRequired(false);
          setError(`Could not initialize the embedded workspace: ${messageFrom(reason)}`);
        }
      }
    }
    void initializeLocalWorkspace();
    return () => {
      active = false;
    };
  }, []);

  function clearEndpointSession() {
    setToken(null);
    setCurrentUser(null);
    setTables([]);
    setAdminTables([]);
    setRoles([]);
    setUsers([]);
    setGroups([]);
    setAcls([]);
    setSelectedTable("");
    setSchema(null);
    setRecords([]);
    setPendingWriteCount(0);
    setRecordSort(null);
    setNextRecordOffset(null);
    setPage("overview");
    setError(null);
    setNotice(null);
    setPassword("");
  }

  async function selectEndpointMode(useEmbeddedApi: boolean) {
    endpointSelectionChanged.current = true;
    clearEndpointSession();
    setHealth(null);
    setIsLocalEmbedded(useEmbeddedApi);
    try {
      window.localStorage.setItem(
        "global-eod-incident-system.api-mode",
        useEmbeddedApi ? "local" : "custom",
      );
    } catch (reason) {
      setError(`Could not save the API connection mode: ${messageFrom(reason)}`);
    }
    if (!useEmbeddedApi) {
      setApiUrl(customApiUrl);
      if (!isTauri()) {
        void restorePendingWriteCount(customApiUrl);
      }
      setSetupRequired(false);
      return;
    }
    if (!localApiUrl) {
      setIsLocalEmbedded(false);
      setSetupRequired(false);
      setError("The embedded API is not available in this app session.");
      return;
    }
    setSetupRequired(null);
    setApiUrl(localApiUrl);
    try {
      setSetupRequired(await invoke<boolean>("needs_admin_setup"));
    } catch (reason) {
      setError(`Could not check local administrator setup: ${messageFrom(reason)}`);
    }
  }

  function updateCustomApiUrl(value: string) {
    endpointSelectionChanged.current = true;
    clearEndpointSession();
    setHealth(null);
    setCustomApiUrl(value);
    setApiUrl(value);
    if (!isTauri() && value.trim()) {
      void restorePendingWriteCount(value.trim());
    }
    try {
      window.localStorage.setItem("global-eod-incident-system.api-mode", "custom");
      if (value.trim()) {
        window.localStorage.setItem("global-eod-incident-system.api-url", value.trim());
      } else {
        window.localStorage.removeItem("global-eod-incident-system.api-url");
      }
    } catch (reason) {
      setError(`Could not save the API endpoint: ${messageFrom(reason)}`);
    }
  }

  async function checkConnection(event?: FormEvent<HTMLFormElement>) {
    event?.preventDefault();
    setIsChecking(true);
    setHealth(null);
    setError(null);
    try {
      const result = await checkApiHealth(apiUrl);
      setHealth(result);
      if (result.status !== "ok" || result.database !== "ok") {
        setError("The API or database is unavailable.");
      }
    } catch (reason) {
      setError(messageFrom(reason));
    } finally {
      setIsChecking(false);
    }
  }

  async function loadTables(
    authToken: string,
    preferredTable?: string,
    cacheScope = currentUser?.sys_id,
    apiEndpoint = apiUrl,
  ): Promise<string | undefined> {
    const result = await apiRequest<TableView[]>(
      apiEndpoint,
      "GET",
      "/api/v1/tables",
      authToken,
      undefined,
      undefined,
      undefined,
      cacheScope,
      () => setNotice("Showing a saved offline snapshot. Reconnect to refresh this data."),
    );
    const availableTables = result ?? [];
    setTables(availableTables);
    const first = availableTables.find((table) => table.name === preferredTable)
      ?? availableTables.find((table) => table.can_read || table.can_create);
    if (first) {
      setRecordSort(null);
      await selectTable(first.name, authToken, availableTables, 0, true, null, cacheScope, apiEndpoint);
    }
    return first?.name;
  }

  async function selectTable(
    tableName: string,
    authToken = token,
    availableTables = tables,
    offset = 0,
    resetPagination = true,
    sort: RecordSort = recordSort,
    cacheScope = currentUser?.sys_id,
    apiEndpoint = apiUrl,
  ) {
    setSelectedTable(tableName);
    setTableSearch(`${tableName}.list`);
    setError(null);
    setNotice(null);
    setNextRecordOffset(null);
    if (resetPagination) {
      setRecordPage(0);
      setRecordPageOffsets([0]);
    }
    if (!authToken || !tableName) {
      setSchema(null);
      setRecords([]);
      return;
    }
    setIsLoadingTable(true);
    try {
      const selected = availableTables.find((table) => table.name === tableName);
      const query = new URLSearchParams({
        limit: String(RECORDS_PER_PAGE),
        offset: String(offset),
      });
      if (sort) {
        query.set("sort_by", sort.field);
        query.set("sort_direction", sort.direction);
      }
      const [tableSchema, tableRecords] = await Promise.all([
        apiRequest<TableSchema>(
          apiEndpoint,
          "GET",
          `/api/v1/tables/${tableName}/schema`,
          authToken,
          undefined,
          undefined,
          undefined,
          cacheScope,
          () => setNotice("Showing a saved offline snapshot. Reconnect to refresh this data."),
        ),
        selected?.can_read
          ? apiRequest<RecordPage>(
              apiEndpoint,
              "GET",
              `/api/v1/tables/${tableName}/records/page`,
              authToken,
              undefined,
              undefined,
              query.toString(),
              cacheScope,
              () => setNotice("Showing a saved offline snapshot. Reconnect to refresh this data."),
            )
          : Promise.resolve(undefined),
      ]);
      setSchema(tableSchema ?? null);
      const currentRecords = tableRecords?.records ?? [];
      const pendingMutations = !isTauri() && cacheScope
        ? await listPendingMutations(apiEndpoint, cacheScope)
        : [];
      setRecords(applyPendingRecordChanges(currentRecords, pendingMutations, tableName));
      setNextRecordOffset(tableRecords?.next_offset ?? null);
      setFormValues(
        Object.fromEntries(
          (tableSchema?.fields ?? [])
            .filter((field) => field.can_create && field.default_value !== null)
            .map((field) => [field.name, String(field.default_value)]),
        ),
      );
    } catch (reason) {
      setError(messageFrom(reason));
      setSchema(null);
      setRecords([]);
      setNextRecordOffset(null);
    } finally {
      setIsLoadingTable(false);
    }
  }

  function navigateToTable(value: string) {
    const tableName = value.trim().toLowerCase().replace(/\.list$/, "");
    if (!tableName) return;
    const table = tables.find((item) => item.name.toLowerCase() === tableName);
    if (!table) {
      setError(`No accessible table matches "${value.trim()}".`);
      setTableSearchOpen(false);
      return;
    }
    setError(null);
    setRecordSort(null);
    setTableSearch(`${table.name}.list`);
    setTableSearchOpen(false);
    setPage("data");
    void selectTable(table.name, token, tables, 0, true, null);
  }

  function sortRecords(field: string) {
    if (!selectedTable || !token) return;
    const nextSort: RecordSort = {
      field,
      direction: recordSort?.field === field && recordSort.direction === "asc" ? "desc" : "asc",
    };
    setRecordSort(nextSort);
    void selectTable(selectedTable, token, tables, 0, true, nextSort);
  }

  function clearRecordSort() {
    if (!recordSort || !selectedTable || !token) return;
    setRecordSort(null);
    void selectTable(selectedTable, token, tables, 0, true, null);
  }

  function handleTableSearchKeyDown(event: KeyboardEvent<HTMLInputElement>) {
    if (event.key === "Enter") {
      event.preventDefault();
      navigateToTable(tableSearch);
    } else if (event.key === "Escape") {
      setTableSearchOpen(false);
    }
  }

  async function goToNextRecordPage() {
    if (nextRecordOffset === null || !selectedTable || !token) return;
    const offsets = [...recordPageOffsets.slice(0, recordPage + 1), nextRecordOffset];
    const page = recordPage + 1;
    setRecordPageOffsets(offsets);
    setRecordPage(page);
    await selectTable(selectedTable, token, tables, nextRecordOffset, false);
  }

  async function goToPreviousRecordPage() {
    if (recordPage === 0 || !selectedTable || !token) return;
    const page = recordPage - 1;
    const offset = recordPageOffsets[page] ?? 0;
    setRecordPage(page);
    setRecordPageOffsets((offsets) => offsets.slice(0, page + 1));
    await selectTable(selectedTable, token, tables, offset, false);
  }

  async function refreshRecords() {
    if (!selectedTable || !token) return;
    await selectTable(
      selectedTable,
      token,
      tables,
      recordPageOffsets[recordPage] ?? 0,
      false,
      recordSort,
    );
  }

  async function login(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    setError(null);
    setNotice(null);
    setIsBusy(true);
    try {
      const result = await apiRequest<LoginResponse>(
        apiUrl,
        "POST",
        "/api/v1/auth/login",
        undefined,
        JSON.stringify({ username, password }),
      );
      if (!result) throw new Error("The API returned an empty login response.");
      setToken(result.access_token);
      setCurrentUser({
        sys_id: result.user.sys_id,
        display_name: result.user.display_name,
        roles: [],
      });
      setPassword("");
      const firstTable = await loadTables(result.access_token, undefined, result.user.sys_id);
      setPage("data");
      setNotice(`Signed in as ${result.user.display_name}.`);
      await replayPendingWrites(result.access_token, result.user.sys_id, firstTable, true);
    } catch (reason) {
      setToken(null);
      setCurrentUser(null);
      setError(messageFrom(reason));
    } finally {
      setIsBusy(false);
    }
  }

  async function startDemo() {
    endpointSelectionChanged.current = true;
    clearEndpointSession();
    setApiUrl(DEMO_API_URL);
    setIsLocalEmbedded(false);
    setSetupRequired(false);
    setHealth(browserDemoHealth());
    setPage("data");
    setError(null);
    setNotice(null);
    setIsBusy(true);
    try {
      window.localStorage.setItem("global-eod-incident-system.api-mode", "demo");
      window.localStorage.removeItem("global-eod-incident-system.api-url");
      const result = await apiRequest<LoginResponse>(
        DEMO_API_URL,
        "POST",
        "/api/v1/auth/login",
        undefined,
        JSON.stringify({ username: "demo", password: "" }),
      );
      if (!result) throw new Error("The browser demo did not return an administrator session.");
      setToken(result.access_token);
      setCurrentUser({
        sys_id: result.user.sys_id,
        display_name: result.user.display_name,
        roles: ["platform_admin"],
      });
      await loadTables(result.access_token, undefined, result.user.sys_id, DEMO_API_URL);
      setPage("data");
      setNotice("Demo workspace ready. Changes are saved only in this browser.");
    } catch (reason) {
      setError(messageFrom(reason));
      setToken(null);
      setCurrentUser(null);
    } finally {
      setIsBusy(false);
    }
  }

  async function createInitialAdmin(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (!isTauri()) {
      setError("Create the first administrator through the API deployment before using the browser client.");
      return;
    }
    setError(null);
    setNotice(null);
    if (bootstrapPassword !== bootstrapPasswordConfirm) {
      setError("The password entries do not match.");
      return;
    }
    setIsBusy(true);
    try {
      await invoke("create_initial_admin", {
        username: bootstrapUsername,
        password: bootstrapPassword,
      });
      setSetupRequired(false);
      setUsername(bootstrapUsername);
      setPassword("");
      setBootstrapPassword("");
      setBootstrapPasswordConfirm("");
      setNotice("Administrator created. Sign in with the password you just set.");
    } catch (reason) {
      setError(messageFrom(reason));
    } finally {
      setIsBusy(false);
    }
  }

  async function signOut() {
    setToken(null);
    setCurrentUser(null);
    setTables([]);
    setAdminTables([]);
    setSelectedTable("");
    setSchema(null);
    setRecords([]);
    setRecordSort(null);
    setPage("overview");
    setNotice("You have been signed out.");
    setError(null);
  }

  async function loadAdmin(authToken = token) {
    if (!authToken) return;
    setError(null);
    setIsBusy(true);
    try {
      const [roleList, userList, groupList, aclList, tableList, adminTableList] = await Promise.all([
        apiRequest<Role[]>(apiUrl, "GET", "/api/v1/admin/roles", authToken),
        apiRequest<AdminUser[]>(apiUrl, "GET", "/api/v1/admin/users", authToken),
        apiRequest<Group[]>(apiUrl, "GET", "/api/v1/admin/groups", authToken),
        apiRequest<Acl[]>(apiUrl, "GET", "/api/v1/admin/acls", authToken),
        apiRequest<TableView[]>(apiUrl, "GET", "/api/v1/tables", authToken),
        apiRequest<TableAdminView[]>(apiUrl, "GET", "/api/v1/admin/tables", authToken),
      ]);
      const roleItems = roleList ?? [];
      const groupItems = groupList ?? [];
      setRoles(roleItems);
      setUsers(userList ?? []);
      setGroups(groupItems);
      setAcls(aclList ?? []);
      setTables(tableList ?? []);
      setAdminTables(adminTableList ?? []);
      setUserForm((form) => ({ ...form, role: form.role || roleItems[0]?.name || "" }));
      setGroupRoleForm((form) => ({
        ...form,
        group_id: form.group_id || groupItems[0]?.sys_id || "",
        role_name: form.role_name || roleItems[0]?.name || "",
      }));
      setMemberForm((form) => ({
        ...form,
        group_id: form.group_id || groupItems[0]?.sys_id || "",
        user_id: form.user_id || (userList ?? [])[0]?.sys_id || "",
      }));
      setAclForm((form) => ({
        ...form,
        table_name: form.table_name || (tableList ?? [])[0]?.name || "",
        role_name: form.role_name || roleItems[0]?.name || "",
        group_id: form.group_id || groupItems[0]?.sys_id || "",
      }));
    } catch (reason) {
      setError(messageFrom(reason));
    } finally {
      setIsBusy(false);
    }
  }

  async function createTable(input: TableDefinition): Promise<boolean> {
    if (!token) return false;
    setError(null);
    setNotice(null);
    setIsBusy(true);
    try {
      await apiRequest<{ name: string }>(
        apiUrl,
        "POST",
        "/api/v1/admin/tables",
        token,
        JSON.stringify(input),
      );
      const [tableList, adminTableList] = await Promise.all([
        apiRequest<TableView[]>(apiUrl, "GET", "/api/v1/tables", token),
        apiRequest<TableAdminView[]>(apiUrl, "GET", "/api/v1/admin/tables", token),
      ]);
      const availableTables = tableList ?? [];
      setTables(availableTables);
      setAdminTables(adminTableList ?? []);
      setRecordSort(null);
      await selectTable(input.name, token, availableTables, 0, true, null);
      setNotice(`Table "${input.name}" created.`);
      return true;
    } catch (reason) {
      setError(messageFrom(reason));
      return false;
    } finally {
      setIsBusy(false);
    }
  }

  async function loadTableFields(table: string): Promise<AdminField[]> {
    if (!token) return [];
    return (await apiRequest<AdminField[]>(
      apiUrl,
      "GET",
      `/api/v1/admin/tables/${encodeURIComponent(table)}/fields`,
      token,
    )) ?? [];
  }

  async function addTableField(table: string, field: AdminFieldDefinition): Promise<boolean> {
    if (!token) return false;
    setError(null);
    setNotice(null);
    setIsBusy(true);
    try {
      await apiRequest<{ sys_id: string }>(
        apiUrl,
        "POST",
        `/api/v1/admin/tables/${encodeURIComponent(table)}/fields`,
        token,
        JSON.stringify(field),
      );
      setNotice(`Field "${field.name}" added to "${table}".`);
      return true;
    } catch (reason) {
      setError(messageFrom(reason));
      return false;
    } finally {
      setIsBusy(false);
    }
  }

  async function manageTableField(
    table: string,
    field: string,
    action: "protect" | "archive" | "restore",
    protectedValue?: boolean,
  ): Promise<boolean> {
    if (!token) return false;
    setError(null);
    setNotice(null);
    setIsBusy(true);
    const encodedTable = encodeURIComponent(table);
    const encodedField = encodeURIComponent(field);
    const path = `/api/v1/admin/tables/${encodedTable}/fields/${encodedField}`;
    const method = action === "protect" ? "PATCH" : action === "archive" ? "DELETE" : "POST";
    try {
      await apiRequest<void>(
        apiUrl,
        method,
        action === "restore" ? `${path}/restore` : path,
        token,
        action === "protect" ? JSON.stringify({ is_protected: protectedValue }) : undefined,
      );
      setNotice(action === "protect"
        ? `Field "${field}" ${protectedValue ? "protected" : "unprotected"}.`
        : `Field "${field}" ${action === "archive" ? "archived" : "restored"}.`);
      return true;
    } catch (reason) {
      setError(messageFrom(reason));
      return false;
    } finally {
      setIsBusy(false);
    }
  }

  async function createRecord(event: FormEvent<HTMLFormElement>): Promise<boolean> {
    event.preventDefault();
    if (!token || !schema) return false;
    setError(null);
    setNotice(null);
    setIsBusy(true);
    try {
      const data: Record<string, unknown> = {};
      for (const field of schema.fields.filter((item) => item.can_create)) {
        const value = formValues[field.name] ?? "";
        if (value === "") continue;
        if (field.field_type === "integer" || field.field_type === "decimal") {
          data[field.name] = Number(value);
        } else if (field.field_type === "boolean") {
          data[field.name] = value === "true";
        } else if (field.field_type === "json") {
          data[field.name] = JSON.parse(value) as unknown;
        } else if (field.field_type === "datetime") {
          data[field.name] = new Date(value).toISOString();
        } else {
          data[field.name] = value;
        }
      }
      const path = `/api/v1/tables/${encodeURIComponent(schema.name)}/records`;
      const body = JSON.stringify(data);
      const idempotencyKey = crypto.randomUUID();
      try {
        await apiRequest(apiUrl, "POST", path, token, body, undefined, undefined, undefined, undefined, idempotencyKey);
      } catch (reason) {
        if (isTauri() || !(reason instanceof ApiNetworkError) || !currentUser) throw reason;
        const now = new Date().toISOString();
        const localRecord: RecordView = {
          sys_id: crypto.randomUUID(),
          data,
          sys_created_on: now,
          sys_created_by: currentUser.sys_id,
          sys_updated_on: now,
          sys_updated_by: currentUser.sys_id,
          sys_mod_count: 0,
          is_pending: true,
          is_local_only: true,
        };
        await queueRecordMutation("POST", path, body, localRecord, idempotencyKey);
        setRecords((visibleRecords) => [localRecord, ...visibleRecords].slice(0, RECORDS_PER_PAGE));
        setFormValues({});
        setNotice("Record saved on this browser and queued to sync when the API is reachable.");
        return true;
      }
      setFormValues({});
      await selectTable(schema.name);
      setNotice("Record created.");
      return true;
    } catch (reason) {
      setError(messageFrom(reason));
      return false;
    } finally {
      setIsBusy(false);
    }
  }

  async function importCsv(event: FormEvent<HTMLFormElement>): Promise<boolean> {
    event.preventDefault();
    if (!token || !schema) return false;
    const fileInput = event.currentTarget.elements.namedItem("csv-file");
    if (!(fileInput instanceof HTMLInputElement) || !fileInput.files?.[0]) {
      setError("Choose a CSV file first.");
      return false;
    }
    const form = event.currentTarget;
    const file = fileInput.files[0];
    setError(null);
    setNotice(null);
    setIsBusy(true);
    try {
      if (file.size > 1_048_576) throw new Error("CSV files must be no larger than 1 MiB.");
      const contents = await file.text();
      const result = await apiRequest<ImportResult>(
        apiUrl,
        "POST",
        `/api/v1/tables/${schema.name}/import/csv`,
        token,
        contents,
        "text/csv; charset=utf-8",
      );
      form.reset();
      await selectTable(schema.name);
      setNotice(`${result?.imported ?? 0} records imported atomically.`);
      return true;
    } catch (reason) {
      setError(messageFrom(reason));
      return false;
    } finally {
      setIsBusy(false);
    }
  }

  async function addSampleData(tableName: string) {
    if (!token) return;
    const csv = getSampleCsv(tableName);
    if (!csv) return;
    setError(null);
    setNotice(null);
    setIsBusy(true);
    try {
      const result = await apiRequest<ImportResult>(
        apiUrl,
        "POST",
        `/api/v1/tables/${tableName}/import/csv`,
        token,
        csv,
        "text/csv; charset=utf-8",
      );
      await selectTable(tableName);
      setNotice(`${result?.imported ?? 0} sample records added.`);
    } catch (reason) {
      setError(messageFrom(reason));
    } finally {
      setIsBusy(false);
    }
  }

  async function saveRecordChanges(
    tableName: string,
    recordId: string,
    patch: Record<string, unknown>,
  ): Promise<boolean> {
    if (!token) return false;
    setError(null);
    setNotice(null);
    setIsBusy(true);
    try {
      const path = `/api/v1/tables/${encodeURIComponent(tableName)}/records/${encodeURIComponent(recordId)}`;
      const body = JSON.stringify(patch);
      const idempotencyKey = crypto.randomUUID();
      try {
        await apiRequest(apiUrl, "PATCH", path, token, body, undefined, undefined, undefined, undefined, idempotencyKey);
      } catch (reason) {
        if (isTauri() || !(reason instanceof ApiNetworkError) || !currentUser) throw reason;
        await queueRecordMutation("PATCH", path, body, null, idempotencyKey);
        setRecords((visibleRecords) => visibleRecords.map((record) => record.sys_id === recordId
          ? {
              ...record,
              data: { ...record.data, ...patch },
              sys_updated_on: new Date().toISOString(),
              sys_mod_count: record.sys_mod_count + 1,
              is_pending: true,
            }
          : record));
        setNotice("Changes saved on this browser and queued to sync when the API is reachable.");
        return true;
      }
      await selectTable(
        tableName,
        token,
        tables,
        recordPageOffsets[recordPage] ?? 0,
        false,
      );
      setNotice("Record updated.");
      return true;
    } catch (reason) {
      setError(messageFrom(reason));
      return false;
    } finally {
      setIsBusy(false);
    }
  }

  async function deleteRecord(tableName: string, recordId: string): Promise<boolean> {
    if (!token) return false;
    setError(null);
    setNotice(null);
    setIsBusy(true);
    try {
      const path = `/api/v1/tables/${encodeURIComponent(tableName)}/records/${encodeURIComponent(recordId)}`;
      const idempotencyKey = crypto.randomUUID();
      try {
        await apiRequest(apiUrl, "DELETE", path, token, undefined, undefined, undefined, undefined, undefined, idempotencyKey);
      } catch (reason) {
        if (isTauri() || !(reason instanceof ApiNetworkError) || !currentUser) throw reason;
        await queueRecordMutation("DELETE", path, "", null, idempotencyKey);
        setRecords((visibleRecords) => visibleRecords.filter((record) => record.sys_id !== recordId));
        setNotice("Record removed on this browser and queued to sync when the API is reachable.");
        return true;
      }
      await selectTable(
        tableName,
        token,
        tables,
        recordPageOffsets[recordPage] ?? 0,
        false,
      );
      setNotice("Record deleted.");
      return true;
    } catch (reason) {
      setError(messageFrom(reason));
      return false;
    } finally {
      setIsBusy(false);
    }
  }

  async function restorePendingWriteCount(endpoint: string): Promise<void> {
    try {
      setPendingWriteCount(await countPendingMutationsForEndpoint(endpoint));
    } catch (reason) {
      setError(`Could not restore saved offline writes: ${messageFrom(reason)}`);
    }
  }

  async function queueRecordMutation(
    method: PendingMutation["method"],
    path: string,
    body: string,
    localRecord: RecordView | null = null,
    idempotencyKey = crypto.randomUUID(),
  ) {
    if (!currentUser) throw new Error("Sign in before saving an offline change.");
    const pending = await listPendingMutations(apiUrl, currentUser.sys_id);
    await addPendingMutation({
      id: idempotencyKey,
      endpoint: apiUrl,
      userId: currentUser.sys_id,
      method,
      path,
      body,
      contentType: "application/json",
      createdAt: Date.now(),
      localRecord,
      lastError: null,
      attemptCount: 0,
      lastAttemptAt: null,
      nextAttemptAt: null,
    });
    setPendingWriteCount(pending.length + 1);
  }

  async function replayPendingWrites(
    authToken = token,
    userId = currentUser?.sys_id,
    tableToRefresh = selectedTable,
    force = false,
  ) {
    if (isTauri() || !authToken || !userId || replayingWrites.current) return;
    replayingWrites.current = true;
    setIsSyncingWrites(true);
    try {
      const pending = await listPendingMutations(apiUrl, userId);
      setPendingWriteCount(pending.length);
      let synced = 0;
      for (const mutation of pending) {
        if (!force && mutation.nextAttemptAt && mutation.nextAttemptAt > Date.now()) {
          continue;
        }
        try {
          await apiRequest(
            apiUrl,
            mutation.method,
            mutation.path,
            authToken,
            mutation.body,
            mutation.contentType,
            undefined,
            undefined,
            undefined,
            mutation.id,
          );
          await removePendingMutation(mutation.id);
          synced += 1;
          setPendingWriteCount(pending.length - synced);
        } catch (reason) {
          const errorMessage = messageFrom(reason);
          await updatePendingMutationError(mutation.id, errorMessage);
          setError(`Could not sync a saved offline write: ${errorMessage}. It remains queued.`);
          return;
        }
      }
      if (synced) {
        if (tableToRefresh) await loadTables(authToken, tableToRefresh, userId);
        setNotice(`${synced} saved offline ${synced === 1 ? "write" : "writes"} synced.`);
      }
    } catch (reason) {
      setError(`Could not read the saved offline writes: ${messageFrom(reason)}`);
    } finally {
      replayingWrites.current = false;
      setIsSyncingWrites(false);
    }
  }

  useEffect(() => {
    if (isTauri() || !token || !currentUser) return;
    const retryWhenOnline = () => void replayPendingWrites();
    window.addEventListener("online", retryWhenOnline);
    return () => window.removeEventListener("online", retryWhenOnline);
  }, [apiUrl, currentUser?.sys_id, token]);

  async function createUser(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    await runAdminAction(async () => {
      await apiRequest(
        apiUrl,
        "POST",
        "/api/v1/admin/users",
        token ?? undefined,
        JSON.stringify({
          username: userForm.username,
          display_name: userForm.display_name,
          password: userForm.password,
          email: userForm.email || null,
          roles: userForm.role ? [userForm.role] : [],
        }),
      );
      setUserForm({ username: "", display_name: "", password: "", email: "", role: roles[0]?.name ?? "" });
      setNotice("User created.");
    });
  }

  async function createGroup(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    await runAdminAction(async () => {
      await apiRequest(
        apiUrl,
        "POST",
        "/api/v1/admin/groups",
        token ?? undefined,
        JSON.stringify(groupForm),
      );
      setGroupForm({ name: "", description: "" });
      setNotice("Group created.");
    });
  }

  async function addGroupMember(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    await runAdminAction(async () => {
      await apiRequest(
        apiUrl,
        "POST",
        `/api/v1/admin/groups/${memberForm.group_id}/members`,
        token ?? undefined,
        JSON.stringify({ user_id: memberForm.user_id }),
      );
      setNotice("User added to group.");
    });
  }

  async function assignGroupRole(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    await runAdminAction(async () => {
      await apiRequest(
        apiUrl,
        "POST",
        `/api/v1/admin/groups/${groupRoleForm.group_id}/roles`,
        token ?? undefined,
        JSON.stringify({ role_name: groupRoleForm.role_name }),
      );
      setNotice("Role assigned to group.");
    });
  }

  async function createAcl(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    await runAdminAction(async () => {
      let condition: unknown;
      try {
        condition = JSON.parse(aclForm.condition);
      } catch {
        throw new Error("ACL condition must be valid JSON.");
      }
      if (condition === null || Array.isArray(condition) || typeof condition !== "object") {
        throw new Error("ACL condition must be a JSON object.");
      }
      await apiRequest(
        apiUrl,
        "POST",
        "/api/v1/admin/acls",
        token ?? undefined,
        JSON.stringify({
          table_name: aclForm.table_name,
          field_name: aclForm.field_name || null,
          operation: aclForm.operation,
          effect: aclForm.effect,
          role_name: aclForm.subject_type === "role" ? aclForm.role_name : null,
          group_id: aclForm.subject_type === "group" ? aclForm.group_id : null,
          condition,
        }),
      );
      setNotice("ACL created.");
    });
  }

  async function runAdminAction(action: () => Promise<void>) {
    setError(null);
    setNotice(null);
    setIsBusy(true);
    try {
      await action();
      await loadAdmin();
    } catch (reason) {
      setError(messageFrom(reason));
    } finally {
      setIsBusy(false);
    }
  }

  const connectionState = isChecking
    ? "checking"
    : health?.status === "ok" && health.database === "ok"
      ? "connected"
      : health
        ? "degraded"
        : error
          ? "offline"
          : "untested";

  return (
    <div className="app-shell">
      <aside className="sidebar">
        <div className="brand">
          <img className="brand-logo" src={explodexLogo} alt="Explodex" />
          <div>
            <div className="brand-name">GLOBAL EOD</div>
            <div className="brand-caption">INCIDENT SYSTEM</div>
          </div>
        </div>
        <div className="nav-label">WORKSPACE</div>
        <nav aria-label="Workspace">
          <NavButton active={page === "overview"} onClick={() => setPage("overview")} icon="◫">Overview</NavButton>
          <NavButton active={page === "data"} onClick={() => setPage("data")} icon="▦">Tables &amp; data</NavButton>
          <NavButton active={page === "access"} onClick={() => { setPage("access"); void loadAdmin(); }} icon="♙">Access control</NavButton>
        </nav>
        <div className="sidebar-footer">
          <span className={`footer-dot ${token ? "" : "disconnected"}`} />
          <div>
            <div className="footer-title">{currentUser?.display_name ?? "LOCAL WORKSPACE"}</div>
            <div className="footer-subtitle">{token ? "Authenticated session" : isTauri() ? "Desktop client" : "Browser client"}</div>
          </div>
        </div>
      </aside>

      <div className="main-panel">
        <header className="topbar">
          <div className="breadcrumb">
            <span>Workspace</span>
            <span className="breadcrumb-divider">/</span>
            <strong>{page === "overview" ? "Overview" : page === "data" ? "Tables & data" : "Access control"}</strong>
          </div>
          <div className="topbar-actions">
            {token && (
              <div className="table-command-search">
                <input
                  type="search"
                  aria-label="Go to table"
                  role="combobox"
                  aria-autocomplete="list"
                  aria-expanded={tableSearchOpen}
                  aria-controls="table-command-options"
                  placeholder="Go to table (incident.list)"
                  value={tableSearch}
                  onChange={(event) => {
                    setTableSearch(event.currentTarget.value);
                    setTableSearchOpen(true);
                  }}
                  onFocus={() => setTableSearchOpen(true)}
                  onBlur={() => setTableSearchOpen(false)}
                  onKeyDown={handleTableSearchKeyDown}
                  autoComplete="off"
                />
                {tableSearchOpen && (
                  <div className="table-command-options" id="table-command-options" role="listbox">
                    {tableSuggestions.length ? tableSuggestions.map((table) => (
                      <button
                        key={table.name}
                        type="button"
                        role="option"
                        aria-selected={false}
                        onMouseDown={(event) => event.preventDefault()}
                        onClick={() => navigateToTable(`${table.name}.list`)}
                      >
                        <code>{table.name}.list</code>
                        <span>{table.plural_label}</span>
                      </button>
                    )) : (
                      <div className="table-command-empty">No accessible tables match.</div>
                    )}
                  </div>
                )}
              </div>
            )}
            <button
              className="theme-toggle"
              type="button"
              aria-pressed={theme === "dark"}
              onClick={() => setTheme((current) => current === "dark" ? "light" : "dark")}
            >
              <span aria-hidden="true">{theme === "dark" ? "☀" : "☾"}</span>
              {theme === "dark" ? "Light theme" : "Dark theme"}
            </button>
            <div className="topbar-tag"><span className="topbar-tag-dot" />{apiUrl === DEMO_API_URL ? "LOCAL DEMO" : "DEVELOPMENT"}</div>
            {token && <button className="text-button" onClick={() => void signOut()}>Sign out</button>}
          </div>
        </header>

        {(error || notice) && (
          <div className="toast-stack">
            {error && (
              <div className="error-message toast-message" role="alert">
                <span aria-hidden="true">!</span>
                <p>{error}</p>
                <button className="toast-dismiss" type="button" aria-label="Dismiss error" onClick={() => setError(null)}>×</button>
              </div>
            )}
            {notice && (
              <div className="notice-message toast-message" role="status">
                <p>{notice}</p>
                <button className="toast-dismiss" type="button" aria-label="Dismiss notification" onClick={() => setNotice(null)}>×</button>
              </div>
            )}
          </div>
        )}

        <main className="content">
          {pendingWriteCount > 0 && (
            <div className="offline-queue-banner" role="status">
              <span>{pendingWriteCount} offline {pendingWriteCount === 1 ? "write is" : "writes are"} waiting to sync.</span>
              <button type="button" onClick={() => void replayPendingWrites(token, currentUser?.sys_id, selectedTable, true)} disabled={isSyncingWrites}>
                {isSyncingWrites ? "Syncing..." : "Sync now"}
              </button>
            </div>
          )}
          {page === "overview" && (
            <Overview
              apiUrl={apiUrl}
              setApiUrl={updateCustomApiUrl}
              selectEndpointMode={(useEmbeddedApi) => void selectEndpointMode(useEmbeddedApi)}
              hasEmbeddedApi={Boolean(localApiUrl)}
              health={health}
              connectionState={connectionState}
              isChecking={isChecking}
              checkConnection={checkConnection}
              loggedIn={Boolean(token)}
              isDemoMode={apiUrl === DEMO_API_URL}
              startDemo={() => void startDemo()}
              username={username}
              setUsername={setUsername}
              password={password}
              setPassword={setPassword}
              login={login}
              isBusy={isBusy}
              isLocalEmbedded={isLocalEmbedded}
              setupRequired={setupRequired}
              bootstrapUsername={bootstrapUsername}
              setBootstrapUsername={setBootstrapUsername}
              bootstrapPassword={bootstrapPassword}
              setBootstrapPassword={setBootstrapPassword}
              bootstrapPasswordConfirm={bootstrapPasswordConfirm}
              setBootstrapPasswordConfirm={setBootstrapPasswordConfirm}
              createInitialAdmin={createInitialAdmin}
              accessibleTableCount={tables.filter((table) => table.can_read).length}
              selectedTableLabel={tables.find((table) => table.name === selectedTable)?.plural_label ?? ""}
              visibleRecordCount={records.length}
              pendingWriteCount={pendingWriteCount}
            />
          )}
          {page === "data" && (
            <DataWorkspace
              loggedIn={Boolean(token)}
              isDemoMode={apiUrl === DEMO_API_URL}
              startDemo={() => void startDemo()}
              apiUrl={apiUrl}
              username={username}
              setUsername={setUsername}
              password={password}
              setPassword={setPassword}
              login={login}
              isLocalEmbedded={isLocalEmbedded}
              setupRequired={setupRequired}
              clearError={() => setError(null)}
              notifyError={setError}
              notifyNotice={setNotice}
              bootstrapUsername={bootstrapUsername}
              setBootstrapUsername={setBootstrapUsername}
              bootstrapPassword={bootstrapPassword}
              setBootstrapPassword={setBootstrapPassword}
              bootstrapPasswordConfirm={bootstrapPasswordConfirm}
              setBootstrapPasswordConfirm={setBootstrapPasswordConfirm}
              createInitialAdmin={createInitialAdmin}
              tables={tables}
              selectedTable={selectedTable}
              selectTable={(name) => {
                setRecordSort(null);
                void selectTable(name, token, tables, 0, true, null);
              }}
              recordPage={recordPage}
              hasPreviousRecordPage={recordPage > 0}
              hasNextRecordPage={nextRecordOffset !== null}
              goToPreviousRecordPage={() => void goToPreviousRecordPage()}
              goToNextRecordPage={() => void goToNextRecordPage()}
              refreshRecords={() => void refreshRecords()}
              isLoadingTable={isLoadingTable}
              schema={schema}
              records={records}
              formValues={formValues}
              setFormValues={setFormValues}
              createRecord={createRecord}
              importCsv={importCsv}
              addSampleData={addSampleData}
              saveRecordChanges={saveRecordChanges}
              deleteRecord={deleteRecord}
              sortState={recordSort}
              sortRecords={sortRecords}
              clearRecordSort={clearRecordSort}
              isBusy={isBusy}
            />
          )}
          {page === "access" && (
            <AccessWorkspace
              loggedIn={Boolean(token)}
              isBusy={isBusy}
              roles={roles}
              users={users}
              groups={groups}
              acls={acls}
              tables={tables}
              adminTables={adminTables}
              userForm={userForm}
              setUserForm={setUserForm}
              groupForm={groupForm}
              setGroupForm={setGroupForm}
              memberForm={memberForm}
              setMemberForm={setMemberForm}
              groupRoleForm={groupRoleForm}
              setGroupRoleForm={setGroupRoleForm}
              aclForm={aclForm}
              setAclForm={setAclForm}
              createUser={createUser}
              createGroup={createGroup}
              addGroupMember={addGroupMember}
              assignGroupRole={assignGroupRole}
              createAcl={createAcl}
              createTable={createTable}
              loadTableFields={loadTableFields}
              addTableField={addTableField}
              manageTableField={manageTableField}
              notifyError={(message) => setError(message)}
            />
          )}
        </main>
        <footer className="app-footer">
          <span>GLOBAL EOD INCIDENT SYSTEM</span>
          <span>Bearer tokens stay in memory for this session</span>
        </footer>
      </div>
    </div>
  );
}

function NavButton({
  active,
  onClick,
  icon,
  children,
}: {
  active: boolean;
  onClick: () => void;
  icon: string;
  children: ReactNode;
}) {
  return (
    <button className={`nav-item nav-button ${active ? "active" : ""}`} onClick={onClick}>
      <span className="nav-icon">{icon}</span>{children}
    </button>
  );
}

function Overview(props: {
  apiUrl: string;
  isDemoMode: boolean;
  startDemo: () => void;
  setApiUrl: (value: string) => void;
  selectEndpointMode: (useEmbeddedApi: boolean) => void;
  hasEmbeddedApi: boolean;
  isLocalEmbedded: boolean;
  setupRequired: boolean | null;
  bootstrapUsername: string;
  setBootstrapUsername: (value: string) => void;
  bootstrapPassword: string;
  setBootstrapPassword: (value: string) => void;
  bootstrapPasswordConfirm: string;
  setBootstrapPasswordConfirm: (value: string) => void;
  health: ApiHealth | null;
  connectionState: string;
  isChecking: boolean;
  checkConnection: (event?: FormEvent<HTMLFormElement>) => void;
  loggedIn: boolean;
  username: string;
  setUsername: (value: string) => void;
  password: string;
  setPassword: (value: string) => void;
  login: (event: FormEvent<HTMLFormElement>) => void;
  createInitialAdmin: (event: FormEvent<HTMLFormElement>) => void;
  isBusy: boolean;
  accessibleTableCount: number;
  selectedTableLabel: string;
  visibleRecordCount: number;
  pendingWriteCount: number;
}) {
  return (
    <>
      <section className="page-heading">
        <div>
          <div className="eyebrow">YOUR SERVICE DESK</div>
          <h1>Global EOD Incident System</h1>
          <p>Work with the embedded SQLite database or connect to a hosted Global EOD API.</p>
        </div>
        <div className="build-tag"><img className="build-tag-icon" src={explodexLogo} alt="Explodex" />{props.isDemoMode ? "Browser demo" : props.isLocalEmbedded ? "Desktop client" : "Browser client"} <span className="build-version">v0.1.0</span></div>
      </section>
      <section className={`connection-banner ${props.connectionState}`}>
        <div className="banner-status-icon" aria-hidden="true">{props.connectionState === "connected" ? "✓" : props.connectionState === "checking" ? "…" : "·"}</div>
        <div className="banner-copy">
          <strong>{props.connectionState === "connected" ? "Platform connected" : props.connectionState === "checking" ? "Checking your platform" : props.connectionState === "offline" ? "Platform not reachable" : "Your workspace is not connected yet"}</strong>
          <span>{props.isDemoMode
            ? "This interactive demo uses a browser-local database; it is not connected to a live API."
            : props.health?.database === "ok"
              ? props.isLocalEmbedded ? "The embedded SQLite database and local API are ready." : "The API and database are responding."
              : "Check the local API before signing in."}</span>
        </div>
        <span className={`status-pill ${props.connectionState}`}><span />{props.connectionState === "connected" ? "HEALTHY" : props.connectionState === "checking" ? "CHECKING" : props.connectionState === "offline" ? "OFFLINE" : "NOT CHECKED"}</span>
      </section>
      {props.loggedIn && (
        <section className="workspace-summary" aria-label="Workspace summary">
          <div className="workspace-stat">
            <span>Accessible tables</span>
            <strong>{props.accessibleTableCount}</strong>
          </div>
          <div className="workspace-stat">
            <span>{props.selectedTableLabel || "Selected table"} records</span>
            <strong>{props.visibleRecordCount}</strong>
          </div>
          <div className="workspace-stat">
            <span>Pending writes</span>
            <strong>{props.pendingWriteCount}</strong>
          </div>
        </section>
      )}
      <div className="dashboard-grid">
        <section className="panel connection-panel">
          <PanelHeading icon="↗" kicker="CONNECTION" title="Backend status" />
          <p className="panel-description">Connect to a hosted Global EOD API, or explore the app without a server using a private browser-local demo database.</p>
          <div className="demo-launch">
            <button type="button" className="primary-button" onClick={props.startDemo} disabled={props.isBusy}>
              {props.isDemoMode && props.loggedIn ? "Restart demo session" : "Start admin demo"}
            </button>
            <p>Runs on this device with IndexedDB. Demo changes persist in this browser and never reach a live API.</p>
          </div>
          <div className="connection-modes" role="group" aria-label="API connection mode">
            {props.hasEmbeddedApi && (
              <button
                type="button"
                className={props.isLocalEmbedded ? "active" : ""}
                aria-pressed={props.isLocalEmbedded}
                disabled={props.isBusy || props.isChecking}
                onClick={() => props.selectEndpointMode(true)}
              >
                This device
              </button>
            )}
            <button
              type="button"
              className={!props.isLocalEmbedded ? "active" : ""}
              aria-pressed={!props.isLocalEmbedded}
              disabled={props.isBusy || props.isChecking}
              onClick={() => props.selectEndpointMode(false)}
            >
              Custom API
            </button>
          </div>
          {!props.isDemoMode && <form className="connection-form" onSubmit={props.checkConnection}>
            <label htmlFor="api-url">{props.isLocalEmbedded ? "Embedded local API" : "Custom API base URL"}</label>
            <div className="input-row">
              <input id="api-url" type="url" value={props.apiUrl} onChange={(event) => props.setApiUrl(event.currentTarget.value)} readOnly={props.isLocalEmbedded} disabled={props.isBusy || props.isChecking} placeholder="https://itsm.example.com" spellCheck={false} autoComplete="url" />
              <button type="submit" disabled={props.isChecking || props.isBusy || !props.apiUrl.trim()}>{props.isChecking ? "Checking..." : "Check connection"}</button>
            </div>
            <div className="input-hint">{props.isLocalEmbedded ? "The app manages this local service and SQLite database automatically." : <>The API must implement the versioned Global EOD REST API and expose <code>/health</code>. Sign in with an account on that service.</>}</div>
          </form>}
          <div className="service-list">
            <ServiceRow name={props.isDemoMode ? "Simulated demo API" : "Global EOD API"} symbol="API" state={props.health?.status ?? "idle"} label={props.health?.status === "ok" ? "Operational" : props.health?.status === "degraded" ? "Degraded" : props.isChecking ? "Checking" : "Not checked"} />
            <ServiceRow name={props.isDemoMode ? "Browser IndexedDB" : props.isLocalEmbedded ? "Embedded SQLite database" : "Database"} symbol="DB" state={props.health?.database ?? "idle"} label={props.health?.database === "ok" ? "Ready" : props.health?.database === "unavailable" ? "Unavailable" : props.isChecking ? "Checking" : "Not checked"} />
          </div>
          {!props.loggedIn && (
            <AuthPanel
              isLocalEmbedded={props.isLocalEmbedded}
              setupRequired={props.setupRequired}
              username={props.username}
              setUsername={props.setUsername}
              password={props.password}
              setPassword={props.setPassword}
              bootstrapUsername={props.bootstrapUsername}
              setBootstrapUsername={props.setBootstrapUsername}
              bootstrapPassword={props.bootstrapPassword}
              setBootstrapPassword={props.setBootstrapPassword}
              bootstrapPasswordConfirm={props.bootstrapPasswordConfirm}
              setBootstrapPasswordConfirm={props.setBootstrapPasswordConfirm}
              login={props.login}
              createInitialAdmin={props.createInitialAdmin}
              isBusy={props.isBusy}
            />
          )}
        </section>
        <aside className="panel setup-panel">
          <PanelHeading icon="i" kicker="GETTING STARTED" title="Your workspace" />
          <ol className="setup-steps">
            <li><span className="step-number">01</span><div><strong>{props.isLocalEmbedded ? "Local database" : "Hosted API"}</strong><p>{props.isLocalEmbedded ? "The app creates and manages its embedded SQLite database." : "Connect to the configured API origin using its own authentication and ACLs."}</p></div></li>
            <li><span className="step-number">02</span><div><strong>{props.isLocalEmbedded ? "Set up an administrator" : "Sign in"}</strong><p>{props.isLocalEmbedded ? "Choose a password for the first local administrator." : "Use an account managed by the selected API service."}</p></div></li>
            <li><span className="step-number">03</span><div><strong>Manage data</strong><p>Use metadata-driven forms or import a CSV file.</p></div></li>
          </ol>
          <div className="setup-note"><span>↗</span>Permissions are checked by the selected API for each table, field, and operation.</div>
        </aside>
      </div>
    </>
  );
}

function AuthPanel(props: {
  isLocalEmbedded: boolean;
  setupRequired: boolean | null;
  username: string;
  setUsername: (value: string) => void;
  password: string;
  setPassword: (value: string) => void;
  bootstrapUsername: string;
  setBootstrapUsername: (value: string) => void;
  bootstrapPassword: string;
  setBootstrapPassword: (value: string) => void;
  bootstrapPasswordConfirm: string;
  setBootstrapPasswordConfirm: (value: string) => void;
  login: (event: FormEvent<HTMLFormElement>) => void;
  createInitialAdmin: (event: FormEvent<HTMLFormElement>) => void;
  isBusy: boolean;
}) {
  if (props.isLocalEmbedded && props.setupRequired === null) {
    return <div className="login-form"><PanelHeading icon="◌" kicker="LOCAL WORKSPACE" title="Preparing your database" /><p className="panel-description">Setting up the embedded SQLite database…</p></div>;
  }
  if (props.setupRequired) {
    return (
      <form className="login-form" onSubmit={props.createInitialAdmin}>
        <PanelHeading icon="♙" kicker="FIRST-RUN SETUP" title="Create the administrator" />
        <p className="panel-description">This account administers the local workspace. Choose a unique password; no default password is installed.</p>
        <TextField label="Administrator username" value={props.bootstrapUsername} onChange={props.setBootstrapUsername} required autoComplete="username" />
        <TextField label="Password (12+ characters)" value={props.bootstrapPassword} onChange={props.setBootstrapPassword} required type="password" autoComplete="new-password" minLength={12} />
        <TextField label="Confirm password" value={props.bootstrapPasswordConfirm} onChange={props.setBootstrapPasswordConfirm} required type="password" autoComplete="new-password" minLength={12} />
        <button type="submit" className="primary-button" disabled={props.isBusy || props.bootstrapPassword.length < 12 || props.bootstrapPasswordConfirm.length < 12}>Create local administrator</button>
      </form>
    );
  }
  return (
    <form className="login-form" onSubmit={props.login}>
      <PanelHeading icon="♙" kicker="AUTHENTICATION" title="Sign in" />
      <div className="form-grid two-columns">
        <TextField label="Username" value={props.username} onChange={props.setUsername} required autoComplete="username" />
        <TextField label="Password" value={props.password} onChange={props.setPassword} required type="password" autoComplete="current-password" />
      </div>
      <button type="submit" className="primary-button" disabled={props.isBusy || !props.username || !props.password}>Sign in to workspace</button>
    </form>
  );
}

function DataWorkspace(props: {
  loggedIn: boolean;
  isDemoMode: boolean;
  startDemo: () => void;
  apiUrl: string;
  isLocalEmbedded: boolean;
  setupRequired: boolean | null;
  clearError: () => void;
  notifyError: (message: string) => void;
  notifyNotice: (message: string) => void;
  username: string;
  setUsername: (value: string) => void;
  password: string;
  setPassword: (value: string) => void;
  login: (event: FormEvent<HTMLFormElement>) => void;
  bootstrapUsername: string;
  setBootstrapUsername: (value: string) => void;
  bootstrapPassword: string;
  setBootstrapPassword: (value: string) => void;
  bootstrapPasswordConfirm: string;
  setBootstrapPasswordConfirm: (value: string) => void;
  createInitialAdmin: (event: FormEvent<HTMLFormElement>) => void;
  tables: TableView[];
  selectedTable: string;
  selectTable: (name: string) => void;
  recordPage: number;
  hasPreviousRecordPage: boolean;
  hasNextRecordPage: boolean;
  goToPreviousRecordPage: () => void;
  goToNextRecordPage: () => void;
  refreshRecords: () => void;
  isLoadingTable: boolean;
  schema: TableSchema | null;
  records: RecordView[];
  formValues: Record<string, string>;
  setFormValues: (value: Record<string, string>) => void;
  createRecord: (event: FormEvent<HTMLFormElement>) => Promise<boolean>;
  importCsv: (event: FormEvent<HTMLFormElement>) => Promise<boolean>;
  addSampleData: (tableName: string) => void;
  saveRecordChanges: (
    tableName: string,
    recordId: string,
    patch: Record<string, unknown>,
  ) => Promise<boolean>;
  deleteRecord: (tableName: string, recordId: string) => Promise<boolean>;
  sortState: RecordSort;
  sortRecords: (field: string) => void;
  clearRecordSort: () => void;
  isBusy: boolean;
}) {
  const [activeModal, setActiveModal] = useState<"create" | "import" | null>(null);
  const [columnsModalOpen, setColumnsModalOpen] = useState(false);
  const [editingRecordId, setEditingRecordId] = useState<string | null>(null);
  const [editValues, setEditValues] = useState<Record<string, string>>({});
  const [editError, setEditError] = useState<string | null>(null);
  const recordsScrollRef = useRef<HTMLDivElement>(null);
  const [recordsScrollTop, setRecordsScrollTop] = useState(0);
  const [columnPreference, setColumnPreference] = useState<{
    tableName: string;
    username: string;
    names: string[];
  } | null>(null);
  const [draftColumnNames, setDraftColumnNames] = useState<string[]>([]);
  const [availableColumnSelection, setAvailableColumnSelection] = useState<string[]>([]);
  const [visibleColumnSelection, setVisibleColumnSelection] = useState<string[]>([]);

  useEffect(() => {
    recordsScrollRef.current?.scrollTo({ top: 0, left: 0 });
    setRecordsScrollTop(0);
  }, [props.recordPage, props.selectedTable]);

  const readableFields = props.schema?.fields.filter((field) => field.can_read) ?? [];
  const columnPreferenceKey = props.schema
    ? `global-eod-incident-system.list-columns.${props.username}.${props.schema.name}`
    : null;
  const legacyColumnPreferenceKey = props.schema
    ? `snowclone.list-columns.${props.username}.${props.schema.name}`
    : null;

  useEffect(() => {
    if (!props.schema || !columnPreferenceKey) return;
    const allNames = readableFields.map((field) => field.name);
    try {
      const saved = window.localStorage.getItem(columnPreferenceKey)
        ?? (legacyColumnPreferenceKey
          ? window.localStorage.getItem(legacyColumnPreferenceKey)
          : null);
      let names = allNames;
      if (saved !== null) {
        const parsed: unknown = JSON.parse(saved);
        if (!Array.isArray(parsed) || parsed.some((name) => typeof name !== "string")) {
          throw new Error("The saved list layout is invalid.");
        }
        names = [...new Set(parsed.filter((name: string) => allNames.includes(name)))];
      }
      setColumnPreference({ tableName: props.schema.name, username: props.username, names });
    } catch (reason) {
      props.notifyError(`Could not load saved list columns: ${messageFrom(reason)}`);
      setColumnPreference({ tableName: props.schema.name, username: props.username, names: allNames });
    }
  }, [columnPreferenceKey, props.notifyError, props.schema, props.username]);

  const visibleColumnNames = columnPreference !== null
      && columnPreference.tableName === props.schema?.name
      && columnPreference.username === props.username
    ? columnPreference.names
    : readableFields.map((field) => field.name);
  const visibleFields = visibleColumnNames
    .map((name) => readableFields.find((field) => field.name === name))
    .filter((field): field is Field => Boolean(field));

  function beginInlineEdit(record: RecordView) {
    setEditingRecordId(record.sys_id);
    setEditError(null);
    setEditValues(
      Object.fromEntries(
        (props.schema?.fields ?? [])
          .filter((field) => field.can_read)
          .map((field) => [field.name, editorValue(field, record.data[field.name])]),
      ),
    );
  }

  function changeTable(tableName: string) {
    setEditingRecordId(null);
    setEditError(null);
    props.selectTable(tableName);
  }

  function sortByColumn(fieldName: string) {
    setEditingRecordId(null);
    setEditError(null);
    props.sortRecords(fieldName);
  }

  function openModal(modal: "create" | "import") {
    props.clearError();
    setActiveModal(modal);
  }

  function openColumnsModal() {
    props.clearError();
    setDraftColumnNames(visibleColumnNames);
    setAvailableColumnSelection([]);
    setVisibleColumnSelection([]);
    setColumnsModalOpen(true);
  }

  function addSelectedColumns() {
    const selected = new Set(availableColumnSelection);
    setDraftColumnNames((names) => [
      ...names,
      ...readableFields.filter((field) => selected.has(field.name) && !names.includes(field.name)).map((field) => field.name),
    ]);
    setAvailableColumnSelection([]);
  }

  function removeSelectedColumns() {
    const selected = new Set(visibleColumnSelection);
    setDraftColumnNames((names) => names.filter((name) => !selected.has(name)));
    setVisibleColumnSelection([]);
  }

  function moveSelectedColumns(direction: -1 | 1) {
    const selected = new Set(visibleColumnSelection);
    setDraftColumnNames((names) => {
      const reordered = [...names];
      if (direction < 0) {
        for (let index = 1; index < reordered.length; index += 1) {
          if (selected.has(reordered[index]) && !selected.has(reordered[index - 1])) {
            [reordered[index - 1], reordered[index]] = [reordered[index], reordered[index - 1]];
          }
        }
      } else {
        for (let index = reordered.length - 2; index >= 0; index -= 1) {
          if (selected.has(reordered[index]) && !selected.has(reordered[index + 1])) {
            [reordered[index], reordered[index + 1]] = [reordered[index + 1], reordered[index]];
          }
        }
      }
      return reordered;
    });
  }

  function saveColumnLayout() {
    if (!props.schema || !columnPreferenceKey) return;
    try {
      window.localStorage.setItem(columnPreferenceKey, JSON.stringify(draftColumnNames));
      setColumnPreference({
        tableName: props.schema.name,
        username: props.username,
        names: draftColumnNames,
      });
      setEditingRecordId(null);
      setEditError(null);
      if (props.sortState && !draftColumnNames.includes(props.sortState.field)) {
        props.clearRecordSort();
      }
      props.notifyNotice("List columns saved for this table.");
      setColumnsModalOpen(false);
    } catch (reason) {
      props.notifyError(`Could not save list columns: ${messageFrom(reason)}`);
    }
  }

  function closeModal() {
    if (!props.isBusy) setActiveModal(null);
  }

  async function submitCreateRecord(event: FormEvent<HTMLFormElement>) {
    if (await props.createRecord(event)) setActiveModal(null);
  }

  async function submitCsvImport(event: FormEvent<HTMLFormElement>) {
    if (await props.importCsv(event)) setActiveModal(null);
  }

  async function saveInlineUpdate(record: RecordView) {
    if (!props.schema) return;
    const changes: Record<string, unknown> = {};
    try {
      for (const field of props.schema.fields.filter((item) => item.can_update && !item.read_only)) {
        const editorText = editValues[field.name] ?? "";
        if (field.mandatory && editorText === "") {
          throw new Error(`${field.label} is required.`);
        }
        const nextValue = parseEditorValue(field, editorText);
        const oldValue = record.data[field.name] ?? null;
        if (JSON.stringify(nextValue) !== JSON.stringify(oldValue)) {
          changes[field.name] = nextValue;
        }
      }
    } catch (reason) {
      setEditError(messageFrom(reason));
      return;
    }
    if (!Object.keys(changes).length) {
      setEditError("No field changes to save.");
      return;
    }
    setEditError(null);
    if (await props.saveRecordChanges(props.schema.name, record.sys_id, changes)) {
      setEditingRecordId(null);
    }
  }

  const hasInlineEdit = Boolean(
    props.schema
      && props.schema.can_update
      && props.schema.fields.some((field) => field.can_update && !field.read_only),
  );
  const bodyScrollTop = Math.max(0, recordsScrollTop - RECORDS_HEADER_HEIGHT);
  const firstRecordIndex = Math.max(
    0,
    Math.floor(bodyScrollTop / RECORD_ROW_HEIGHT) - RECORDS_OVERSCAN,
  );
  const lastRecordIndex = Math.min(
    props.records.length,
    Math.ceil(
      (bodyScrollTop + RECORDS_VIEWPORT_HEIGHT - RECORDS_HEADER_HEIGHT) / RECORD_ROW_HEIGHT,
    ) + RECORDS_OVERSCAN,
  );
  const visibleRecords = props.records.slice(firstRecordIndex, lastRecordIndex);
  const topSpacerHeight = firstRecordIndex * RECORD_ROW_HEIGHT;
  const bottomSpacerHeight = (props.records.length - lastRecordIndex) * RECORD_ROW_HEIGHT;
  const tableColumnCount = visibleFields.length + 2 + (hasInlineEdit || props.schema?.can_delete ? 1 : 0);
  const availableFields = readableFields.filter((field) => !draftColumnNames.includes(field.name));

  return (
    <>
      <section className="page-heading">
        <div><div className="eyebrow">RECORD WORKSPACE</div><h1>Tables &amp; data</h1><p>Browse, search, and edit records in your tables.</p></div>
        {props.loggedIn && props.schema && <label className="table-picker"><span>TABLE</span><select value={props.selectedTable} onChange={(event) => changeTable(event.currentTarget.value)}>{props.tables.map((table) => <option key={table.name} value={table.name}>{table.plural_label}</option>)}</select></label>}
      </section>
      {!props.loggedIn ? (
        <section className="panel login-required">
          <AuthPanel
            isLocalEmbedded={props.isLocalEmbedded}
            setupRequired={props.setupRequired}
            username={props.username}
            setUsername={props.setUsername}
            password={props.password}
            setPassword={props.setPassword}
            bootstrapUsername={props.bootstrapUsername}
            setBootstrapUsername={props.setBootstrapUsername}
            bootstrapPassword={props.bootstrapPassword}
            setBootstrapPassword={props.setBootstrapPassword}
            bootstrapPasswordConfirm={props.bootstrapPasswordConfirm}
            setBootstrapPasswordConfirm={props.setBootstrapPasswordConfirm}
            login={props.login}
            createInitialAdmin={props.createInitialAdmin}
            isBusy={props.isBusy}
          />
          <div className="demo-launch">
            <button type="button" className="primary-button" onClick={props.startDemo} disabled={props.isBusy}>
              {props.isDemoMode ? "Continue as demo administrator" : "Start admin demo"}
            </button>
            <p>Explore sample tables and records in a browser-local database. Nothing is sent to a server.</p>
          </div>
        </section>
      ) : !props.tables.length ? (
        <div className="panel empty-state">No tables are available to your account. Ask an administrator to review table ACLs.</div>
      ) : (
        <>
          <div className="table-toolbar">
            <div className="table-toolbar-copy">
              <strong>{props.schema?.plural_label ?? "Records"}</strong>
              <span>{props.schema?.description}</span>
            </div>
            {props.schema && (
              <div className="table-toolbar-actions">
                {props.schema.can_read && (
                  <button className="secondary-button" type="button" onClick={openColumnsModal} disabled={props.isLoadingTable}>Configure columns</button>
                )}
                {props.schema.can_create && <>
                <button className="secondary-button" type="button" onClick={() => openModal("import")} disabled={props.isBusy}>Import CSV</button>
                {getSampleCsv(props.schema.name) && (
                  <button className="secondary-button" type="button" onClick={() => props.addSampleData(props.selectedTable)} disabled={props.isBusy}>Add sample data</button>
                )}
                <button className="primary-button" type="button" onClick={() => openModal("create")} disabled={props.isBusy}>＋ New record</button>
                </>}
              </div>
            )}
          </div>
          {props.schema?.can_read && (
            <section className="panel records-panel">
              <div className="records-heading"><PanelHeading icon="▤" kicker="TABLE RECORDS" title={`${props.records.length} records on page ${props.recordPage + 1}`} /><button className="secondary-button compact" onClick={props.refreshRecords} disabled={props.isLoadingTable}>Refresh</button></div>
              <div
                className="table-scroll"
                ref={recordsScrollRef}
                onScroll={(event) => setRecordsScrollTop(event.currentTarget.scrollTop)}
              >
                <table className="records-table" aria-rowcount={props.records.length + 1}>
                  <colgroup>
                    <col style={{ width: "220px" }} />
                    {visibleFields.map((field) => <col key={field.name} style={{ width: "190px" }} />)}
                    <col style={{ width: "185px" }} />
                    {(hasInlineEdit || props.schema?.can_delete) && <col style={{ width: "150px" }} />}
                  </colgroup>
                  <thead><tr><th>Record</th>{visibleFields.map((field) => {
                  const isSorted = props.sortState?.field === field.name;
                  return (
                    <th key={field.name} aria-sort={isSorted ? (props.sortState?.direction === "asc" ? "ascending" : "descending") : "none"}>
                      <button className="sort-header" type="button" onClick={() => sortByColumn(field.name)} disabled={props.isLoadingTable}>
                        <span>{field.label}</span>
                        <span className={`sort-indicator ${isSorted ? "active" : ""}`} aria-hidden="true">
                          {isSorted ? props.sortState?.direction === "asc" ? "↑" : "↓" : "↕"}
                        </span>
                      </button>
                    </th>
                  );
                })}<th>Updated</th>{(hasInlineEdit || props.schema?.can_delete) && <th>Actions</th>}</tr></thead>
                  <tbody>
                    {topSpacerHeight > 0 && (
                      <tr className="virtual-spacer-row" aria-hidden="true" style={{ height: topSpacerHeight }}>
                        <td colSpan={tableColumnCount} />
                      </tr>
                    )}
                    {visibleRecords.map((record, visibleIndex) => {
                    const isEditing = editingRecordId === record.sys_id;
                    return (
                      <tr
                        key={record.sys_id}
                        className={`virtual-record-row${isEditing ? " record-row-editing" : ""}`}
                        aria-rowindex={firstRecordIndex + visibleIndex + 2}
                      >
                        <td>
                          {hasInlineEdit
                            ? <button className="record-open" type="button" onClick={() => beginInlineEdit(record)} disabled={props.isBusy || props.isLoadingTable || record.is_local_only}>{recordTitle(record, props.schema, visibleColumnNames)}</button>
                            : <span>{recordTitle(record, props.schema, visibleColumnNames)}</span>}
                          <small>{record.is_pending ? "Pending sync" : record.sys_id.slice(0, 8)}</small>
                        </td>
                        {visibleFields.map((field) => (
                          <td key={field.name}>
                            {isEditing && field.can_update && !field.read_only
                              ? <InlineMetadataField
                                  field={field}
                                  value={editValues[field.name] ?? ""}
                                  onChange={(value) => setEditValues({ ...editValues, [field.name]: value })}
                                />
                              : displayValue(record.data[field.name])}
                          </td>
                        ))}
                        <td>{new Date(record.sys_updated_on).toLocaleString()}</td>
                        {(hasInlineEdit || props.schema?.can_delete) && (
                          <td className="inline-actions">
                            {isEditing ? (
                              <>
                                <button className="inline-action save" type="button" onClick={() => void saveInlineUpdate(record)} disabled={props.isBusy || props.isLoadingTable}>Save</button>
                                <button className="inline-action" type="button" onClick={() => { setEditingRecordId(null); setEditError(null); }} disabled={props.isBusy}>Cancel</button>
                                {editError && <span className="inline-edit-error" role="alert">{editError}</span>}
                              </>
                            ) : (
                              <>
                                {hasInlineEdit && <button className="inline-action" type="button" onClick={() => beginInlineEdit(record)} disabled={props.isBusy || props.isLoadingTable || record.is_local_only}>Edit</button>}
                                {props.schema?.can_delete && !record.is_local_only && (
                                  <button
                                    className="inline-action"
                                    type="button"
                                    onClick={() => {
                                      if (window.confirm("Delete this record? It will remain pending until the API is reachable.")) {
                                        void props.deleteRecord(props.schema!.name, record.sys_id);
                                      }
                                    }}
                                    disabled={props.isBusy || props.isLoadingTable}
                                  >
                                    Delete
                                  </button>
                                )}
                              </>
                            )}
                          </td>
                        )}
                      </tr>
                    );
                    })}
                    {bottomSpacerHeight > 0 && (
                      <tr className="virtual-spacer-row" aria-hidden="true" style={{ height: bottomSpacerHeight }}>
                        <td colSpan={tableColumnCount} />
                      </tr>
                    )}
                  </tbody>
                </table>
                {!props.records.length && (
                  <div className="table-empty-state">No records found, or the current page is empty.</div>
                )}
              </div>
              <div className="records-pagination">
                <span>{props.records.length ? `Showing ${props.recordPage * RECORDS_PER_PAGE + 1}–${props.recordPage * RECORDS_PER_PAGE + props.records.length}` : "No records on this page"}</span>
                <div>
                  <button className="secondary-button compact" type="button" onClick={props.goToPreviousRecordPage} disabled={!props.hasPreviousRecordPage || props.isLoadingTable}>Previous</button>
                  <span className="page-number">Page {props.recordPage + 1}</span>
                  <button className="secondary-button compact" type="button" onClick={props.goToNextRecordPage} disabled={!props.hasNextRecordPage || props.isLoadingTable}>Next 100</button>
                </div>
              </div>
            </section>
          )}
        </>
      )}
      {activeModal && props.schema && (
        <WorkspaceModal title={activeModal === "create" ? `New ${props.schema.label}` : "Import CSV"} onClose={closeModal}>
          {activeModal === "create" ? (
            <form className="record-form" onSubmit={(event) => void submitCreateRecord(event)}>
              <div className="form-grid">
                {props.schema.fields.filter((field) => field.can_create && !field.read_only).map((field) => (
                  <MetadataField
                    key={field.name}
                    field={field}
                    value={props.formValues[field.name] ?? ""}
                    onChange={(value) => props.setFormValues({ ...props.formValues, [field.name]: value })}
                    multiline={["description", "text", "root_cause"].includes(field.name) || field.field_type === "json"}
                  />
                ))}
              </div>
              <div className="modal-actions">
                <button className="secondary-button" type="button" onClick={closeModal} disabled={props.isBusy}>Cancel</button>
                <button className="primary-button" type="submit" disabled={props.isBusy}>{props.isBusy ? "Creating..." : "Create record"}</button>
              </div>
            </form>
          ) : (
            <>
              <p className="panel-description">Use field names as the first-row headers. Imports are atomic: any invalid row rejects the entire file.</p>
              <form className="record-form" onSubmit={(event) => void submitCsvImport(event)}>
                <label className="field-control">
                  <span>CSV file <em>Max 1 MiB / 1,000 rows</em></span>
                  <input type="file" name="csv-file" accept=".csv,text/csv" required />
                </label>
                <p className="csv-hint">Example file: <code>samples/cmdb_ci.csv</code>. Use UTF-8 CSV.</p>
                <div className="modal-actions">
                  <button className="secondary-button" type="button" onClick={closeModal} disabled={props.isBusy}>Cancel</button>
                  <button className="primary-button" type="submit" disabled={props.isBusy}>{props.isBusy ? "Importing..." : "Validate and import"}</button>
                </div>
              </form>
            </>
          )}
        </WorkspaceModal>
      )}
      {columnsModalOpen && props.schema && (
        <WorkspaceModal title={`Configure ${props.schema.label} columns`} onClose={() => setColumnsModalOpen(false)}>
          <p className="panel-description">Choose which readable fields appear in this table. Your selection is saved for this user and table.</p>
          <div className="slushbucket">
            <label className="slushbucket-list">
              <span>Available fields</span>
              <select
                multiple
                size={12}
                aria-label="Available fields"
                value={availableColumnSelection}
                onChange={(event) => setAvailableColumnSelection(Array.from(event.currentTarget.selectedOptions, (option) => option.value))}
              >
                {availableFields.map((field) => <option key={field.name} value={field.name}>{field.label} ({field.name})</option>)}
              </select>
            </label>
            <div className="slushbucket-actions">
              <button className="secondary-button" type="button" onClick={addSelectedColumns} disabled={!availableColumnSelection.length} aria-label="Add selected fields">Add →</button>
              <button className="secondary-button" type="button" onClick={removeSelectedColumns} disabled={!visibleColumnSelection.length} aria-label="Remove selected fields">← Remove</button>
              <button className="secondary-button" type="button" onClick={() => moveSelectedColumns(-1)} disabled={!visibleColumnSelection.length} aria-label="Move selected fields up">↑ Move up</button>
              <button className="secondary-button" type="button" onClick={() => moveSelectedColumns(1)} disabled={!visibleColumnSelection.length} aria-label="Move selected fields down">↓ Move down</button>
            </div>
            <label className="slushbucket-list">
              <span>Visible fields</span>
              <select
                multiple
                size={12}
                aria-label="Visible fields"
                value={visibleColumnSelection}
                onChange={(event) => setVisibleColumnSelection(Array.from(event.currentTarget.selectedOptions, (option) => option.value))}
              >
                {draftColumnNames.map((name) => {
                  const field = readableFields.find((item) => item.name === name);
                  return field ? <option key={field.name} value={field.name}>{field.label} ({field.name})</option> : null;
                })}
              </select>
            </label>
          </div>
          <div className="modal-actions">
            <button className="secondary-button" type="button" onClick={() => setColumnsModalOpen(false)}>Cancel</button>
            <button className="primary-button" type="button" onClick={saveColumnLayout}>Save columns</button>
          </div>
        </WorkspaceModal>
      )}
    </>
  );
}

function WorkspaceModal(props: { title: string; onClose: () => void; children: ReactNode }) {
  const dialogRef = useRef<HTMLDivElement>(null);
  const onCloseRef = useRef(props.onClose);
  onCloseRef.current = props.onClose;

  useEffect(() => {
    const previousFocus = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    const dialog = dialogRef.current;
    const focusableSelector = "button:not([disabled]), input:not([disabled]), select:not([disabled]), textarea:not([disabled]), [tabindex]:not([tabindex='-1'])";
    const focusables = () => dialog?.querySelectorAll<HTMLElement>(focusableSelector) ?? [];
    (focusables()[0] ?? dialog)?.focus();
    const previousOverflow = document.body.style.overflow;
    document.body.style.overflow = "hidden";

    function handleKeyDown(event: globalThis.KeyboardEvent) {
      if (event.key === "Escape") {
        event.preventDefault();
        onCloseRef.current();
        return;
      }
      if (event.key !== "Tab") return;
      const items = focusables();
      if (!items.length) {
        event.preventDefault();
        dialog?.focus();
        return;
      }
      const first = items[0];
      const last = items[items.length - 1];
      if (event.shiftKey && document.activeElement === first) {
        event.preventDefault();
        last.focus();
      } else if (!event.shiftKey && document.activeElement === last) {
        event.preventDefault();
        first.focus();
      }
    }

    document.addEventListener("keydown", handleKeyDown);
    return () => {
      document.removeEventListener("keydown", handleKeyDown);
      document.body.style.overflow = previousOverflow;
      previousFocus?.focus();
    };
  }, []);

  return (
    <div className="modal-overlay" onMouseDown={(event) => { if (event.target === event.currentTarget) props.onClose(); }}>
      <div
        ref={dialogRef}
        className="workspace-modal"
        role="dialog"
        aria-modal="true"
        aria-labelledby="workspace-modal-title"
        tabIndex={-1}
      >
        <div className="modal-heading">
          <h2 id="workspace-modal-title">{props.title}</h2>
          <button className="modal-close" type="button" aria-label="Close dialog" onClick={props.onClose}>×</button>
        </div>
        <div className="modal-content">{props.children}</div>
      </div>
    </div>
  );
}

function AccessWorkspace(props: {
  loggedIn: boolean;
  isBusy: boolean;
  roles: Role[];
  users: AdminUser[];
  groups: Group[];
  acls: Acl[];
  tables: TableView[];
  adminTables: TableAdminView[];
  loadTableFields: (table: string) => Promise<AdminField[]>;
  addTableField: (table: string, field: AdminFieldDefinition) => Promise<boolean>;
  manageTableField: (
    table: string,
    field: string,
    action: "protect" | "archive" | "restore",
    protectedValue?: boolean,
  ) => Promise<boolean>;
  notifyError: (message: string) => void;
  userForm: { username: string; display_name: string; password: string; email: string; role: string };
  setUserForm: (value: { username: string; display_name: string; password: string; email: string; role: string }) => void;
  groupForm: { name: string; description: string };
  setGroupForm: (value: { name: string; description: string }) => void;
  memberForm: { group_id: string; user_id: string };
  setMemberForm: (value: { group_id: string; user_id: string }) => void;
  groupRoleForm: { group_id: string; role_name: string };
  setGroupRoleForm: (value: { group_id: string; role_name: string }) => void;
  aclForm: { table_name: string; field_name: string; operation: string; effect: string; subject_type: string; role_name: string; group_id: string; condition: string };
  setAclForm: (value: { table_name: string; field_name: string; operation: string; effect: string; subject_type: string; role_name: string; group_id: string; condition: string }) => void;
  createUser: (event: FormEvent<HTMLFormElement>) => void;
  createGroup: (event: FormEvent<HTMLFormElement>) => void;
  addGroupMember: (event: FormEvent<HTMLFormElement>) => void;
  assignGroupRole: (event: FormEvent<HTMLFormElement>) => void;
  createAcl: (event: FormEvent<HTMLFormElement>) => void;
  createTable: (definition: TableDefinition) => Promise<boolean>;
}) {
  const [createTableOpen, setCreateTableOpen] = useState(false);
  const [fieldTable, setFieldTable] = useState(props.adminTables[0]?.name ?? "");
  const [adminFields, setAdminFields] = useState<AdminField[]>([]);
  const [fieldModalOpen, setFieldModalOpen] = useState(false);
  const [fieldDraft, setFieldDraft] = useState<TableFieldDraft>({
    name: "",
    label: "",
    field_type: "string",
    max_length: "",
    mandatory: false,
    read_only: false,
    is_protected: false,
    reference_table: "",
    choices: "",
  });
  const [tableDraft, setTableDraft] = useState({
    name: "",
    label: "",
    plural_label: "",
    description: "",
    parent_table: "",
    is_extendable: true,
  });
  const [tableFieldDrafts, setTableFieldDrafts] = useState<TableFieldDraft[]>([{
    name: "name",
    label: "Name",
    field_type: "string",
    max_length: "",
    mandatory: true,
    read_only: false,
    is_protected: false,
    reference_table: "",
    choices: "",
  }]);

  useEffect(() => {
    if (!props.adminTables.some((table) => table.name === fieldTable)) {
      setFieldTable(props.adminTables[0]?.name ?? "");
    }
  }, [fieldTable, props.adminTables]);

  useEffect(() => {
    if (!props.loggedIn || !fieldTable) {
      setAdminFields([]);
      return;
    }
    let active = true;
    void props.loadTableFields(fieldTable)
      .then((fields) => {
        if (active) setAdminFields(fields);
      })
      .catch((reason: unknown) => {
        if (active) props.notifyError(`Could not load table fields: ${messageFrom(reason)}`);
      });
    return () => {
      active = false;
    };
  }, [fieldTable, props.loggedIn]);

  function updateTableField(index: number, patch: Partial<TableFieldDraft>) {
    setTableFieldDrafts((fields) => fields.map((field, currentIndex) =>
      currentIndex === index ? { ...field, ...patch } : field,
    ));
  }

  async function refreshAdminFields() {
    if (!fieldTable) return;
    try {
      setAdminFields(await props.loadTableFields(fieldTable));
    } catch (reason) {
      props.notifyError(`Could not refresh table fields: ${messageFrom(reason)}`);
    }
  }

  function resetFieldDraft() {
    setFieldDraft({
      name: "",
      label: "",
      field_type: "string",
      max_length: "",
      mandatory: false,
      read_only: false,
      is_protected: false,
      reference_table: "",
      choices: "",
    });
  }

  async function submitFieldCreation(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (!fieldTable || !await props.addTableField(fieldTable, tableFieldDefinition(fieldDraft))) return;
    setFieldModalOpen(false);
    resetFieldDraft();
    await refreshAdminFields();
  }

  async function updateProtection(field: AdminField, isProtected: boolean) {
    if (await props.manageTableField(field.owner_table, field.name, "protect", isProtected)) {
      await refreshAdminFields();
    }
  }

  async function archiveField(field: AdminField) {
    const confirmed = window.confirm(
      `Archive "${field.label}"? This also hides it from child tables that inherit it. The field definition and existing record values will be preserved and can be restored later.`,
    );
    if (confirmed && await props.manageTableField(field.owner_table, field.name, "archive")) {
      await refreshAdminFields();
    }
  }

  async function restoreField(field: AdminField) {
    if (await props.manageTableField(field.owner_table, field.name, "restore")) {
      await refreshAdminFields();
    }
  }

  async function submitTableCreation(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    const definition: TableDefinition = {
      ...tableDraft,
      parent_table: tableDraft.parent_table || null,
      fields: tableFieldDrafts.map(tableFieldDefinition),
    };
    if (await props.createTable(definition)) {
      setCreateTableOpen(false);
      setTableDraft({ name: "", label: "", plural_label: "", description: "", parent_table: "", is_extendable: true });
      setTableFieldDrafts([]);
    }
  }

  if (!props.loggedIn) {
    return <><section className="page-heading"><div><div className="eyebrow">PLATFORM SECURITY</div><h1>Access control</h1><p>Manage users, roles, groups, and table ACLs.</p></div></section><div className="panel empty-state">Sign in with an administrator account to manage access controls.</div></>;
  }
  const roleOptions = props.roles.map((role) => <option key={role.sys_id} value={role.name}>{role.name}</option>);
  const groupOptions = props.groups.map((group) => <option key={group.sys_id} value={group.sys_id}>{group.name}</option>);
  const tableOptions = props.tables.map((table) => <option key={table.name} value={table.name}>{table.name}</option>);
  return (
    <>
      <section className="page-heading"><div><div className="eyebrow">PLATFORM SECURITY</div><h1>Access control</h1><p>Create users, manage group membership and roles, and configure ACL policies.</p></div></section>
      <section className="panel admin-panel table-management-panel">
        <div className="records-heading">
          <PanelHeading icon="▦" kicker="TABLE METADATA" title={`${props.adminTables.length} tables`} />
          <button
            className="primary-button"
            type="button"
            onClick={() => {
              setTableDraft({ name: "", label: "", plural_label: "", description: "", parent_table: "", is_extendable: true });
              setTableFieldDrafts([{
                name: "name",
                label: "Name",
                field_type: "string",
                max_length: "",
                mandatory: true,
                read_only: false,
                is_protected: false,
                reference_table: "",
                choices: "",
              }]);
              setCreateTableOpen(true);
            }}
            disabled={props.isBusy}
          >
            ＋ Create table
          </button>
        </div>
        <p className="panel-description">Create standalone tables or extend an existing table to inherit its fields. New tables use the same metadata-driven records API.</p>
        <div className="table-admin-list">
          {props.adminTables.map((table) => (
            <div className="table-admin-row" key={table.name}>
              <div><strong>{table.plural_label}</strong><span>{table.name}{table.parent_table ? ` · extends ${table.parent_table}` : " · standalone"}</span></div>
              <span className={`table-extendable ${table.is_extendable ? "yes" : ""}`}>{table.is_extendable ? "Extendable" : "Closed"}</span>
            </div>
          ))}
          {!props.adminTables.length && <div className="empty-state">No active table metadata is available.</div>}
        </div>
      </section>
      <section className="panel admin-panel table-fields-panel">
        <div className="records-heading">
          <PanelHeading icon="⚙" kicker="FIELD METADATA" title="Manage table fields" />
          <div className="field-admin-toolbar">
            <label className="field-control">
              <span>Table</span>
              <select value={fieldTable} onChange={(event) => setFieldTable(event.currentTarget.value)}>
                {props.adminTables.map((table) => <option key={table.name} value={table.name}>{table.label} ({table.name})</option>)}
              </select>
            </label>
            <button className="primary-button" type="button" onClick={() => { resetFieldDraft(); setFieldModalOpen(true); }} disabled={!fieldTable || props.isBusy}>＋ Add field</button>
          </div>
        </div>
        <p className="panel-description">Add fields to an existing table, protect custom fields from archiving, or archive and restore them. Archived fields disappear from forms and schemas; field metadata and record values remain stored.</p>
        <div className="field-admin-list">
          {adminFields.map((field) => (
            <div className={`field-admin-row ${field.is_active ? "" : "archived"}`} key={field.sys_id}>
              <div className="field-admin-copy">
                <strong>{field.label} <small>{field.name}</small></strong>
                <span>{field.owner_table} · {field.field_type} · {field.is_custom ? "Custom" : "Built-in"}{field.is_active ? "" : " · Archived"}</span>
              </div>
              <div className="field-admin-actions">
                {field.is_custom ? (
                  <>
                    <label className="checkbox-field">
                      <input type="checkbox" checked={field.is_protected} disabled={props.isBusy} onChange={(event) => void updateProtection(field, event.currentTarget.checked)} />
                      <span>Protected</span>
                    </label>
                    {field.is_active
                      ? <button className="text-button" type="button" onClick={() => void archiveField(field)} disabled={props.isBusy || field.is_protected}>Archive</button>
                      : <button className="text-button" type="button" onClick={() => void restoreField(field)} disabled={props.isBusy}>Restore</button>}
                  </>
                ) : <span className="field-built-in">Protected built-in</span>}
              </div>
            </div>
          ))}
          {!adminFields.length && <div className="empty-state">{fieldTable ? "No fields are defined for this table." : "Create a table before managing fields."}</div>}
        </div>
      </section>
      <div className="admin-grid">
        <section className="panel admin-panel">
          <PanelHeading icon="♙" kicker="IDENTITY" title="Create user" />
          <form className="record-form" onSubmit={props.createUser}>
            <TextField label="Username" value={props.userForm.username} onChange={(value) => props.setUserForm({ ...props.userForm, username: value })} required />
            <TextField label="Display name" value={props.userForm.display_name} onChange={(value) => props.setUserForm({ ...props.userForm, display_name: value })} required />
            <TextField label="Email (optional)" value={props.userForm.email} onChange={(value) => props.setUserForm({ ...props.userForm, email: value })} type="email" />
            <TextField label="Initial password (12+ characters)" value={props.userForm.password} onChange={(value) => props.setUserForm({ ...props.userForm, password: value })} type="password" required minLength={12} />
            <label className="field-control"><span>Initial role</span><select value={props.userForm.role} onChange={(event) => props.setUserForm({ ...props.userForm, role: event.currentTarget.value })}><option value="">No direct role</option>{roleOptions}</select></label>
            <button className="primary-button" disabled={props.isBusy || !props.roles.length}>Create user</button>
          </form>
        </section>
        <section className="panel admin-panel">
          <PanelHeading icon="▤" kicker="GROUPS" title="Create group" />
          <form className="record-form" onSubmit={props.createGroup}>
            <TextField label="Group name" value={props.groupForm.name} onChange={(value) => props.setGroupForm({ ...props.groupForm, name: value })} required />
            <TextField label="Description" value={props.groupForm.description} onChange={(value) => props.setGroupForm({ ...props.groupForm, description: value })} />
            <button className="primary-button" disabled={props.isBusy}>Create group</button>
          </form>
          <form className="record-form separator-top" onSubmit={props.addGroupMember}>
            <h3>Add group member</h3>
            <label className="field-control"><span>Group</span><select required value={props.memberForm.group_id} onChange={(event) => props.setMemberForm({ ...props.memberForm, group_id: event.currentTarget.value })}>{groupOptions}</select></label>
            <label className="field-control"><span>User</span><select required value={props.memberForm.user_id} onChange={(event) => props.setMemberForm({ ...props.memberForm, user_id: event.currentTarget.value })}>{props.users.map((user) => <option key={user.sys_id} value={user.sys_id}>{user.display_name} ({user.username})</option>)}</select></label>
            <button className="secondary-button" disabled={props.isBusy || !props.users.length || !props.groups.length}>Add member</button>
          </form>
          <form className="record-form separator-top" onSubmit={props.assignGroupRole}>
            <h3>Assign role to group</h3>
            <label className="field-control"><span>Group</span><select required value={props.groupRoleForm.group_id} onChange={(event) => props.setGroupRoleForm({ ...props.groupRoleForm, group_id: event.currentTarget.value })}>{groupOptions}</select></label>
            <label className="field-control"><span>Role</span><select required value={props.groupRoleForm.role_name} onChange={(event) => props.setGroupRoleForm({ ...props.groupRoleForm, role_name: event.currentTarget.value })}>{roleOptions}</select></label>
            <button className="secondary-button" disabled={props.isBusy || !props.roles.length || !props.groups.length}>Assign role</button>
          </form>
        </section>
        <section className="panel admin-panel">
          <PanelHeading icon="⌑" kicker="AUTHORIZATION" title="Create ACL" />
          <p className="panel-description">Deny rules take precedence. Leave the condition as an empty object to apply it to all records.</p>
          <form className="record-form" onSubmit={props.createAcl}>
            <label className="field-control"><span>Table</span><select required value={props.aclForm.table_name} onChange={(event) => props.setAclForm({ ...props.aclForm, table_name: event.currentTarget.value })}>{tableOptions}</select></label>
            <TextField label="Field (optional)" value={props.aclForm.field_name} onChange={(value) => props.setAclForm({ ...props.aclForm, field_name: value })} />
            <div className="form-grid two-columns">
              <label className="field-control"><span>Operation</span><select value={props.aclForm.operation} onChange={(event) => props.setAclForm({ ...props.aclForm, operation: event.currentTarget.value })}>{["create", "read", "update", "delete"].map((item) => <option key={item}>{item}</option>)}</select></label>
              <label className="field-control"><span>Effect</span><select value={props.aclForm.effect} onChange={(event) => props.setAclForm({ ...props.aclForm, effect: event.currentTarget.value })}><option value="allow">Allow</option><option value="deny">Deny</option></select></label>
            </div>
            <label className="field-control"><span>Subject</span><select value={props.aclForm.subject_type} onChange={(event) => props.setAclForm({ ...props.aclForm, subject_type: event.currentTarget.value })}><option value="role">Role</option><option value="group">Group</option></select></label>
            {props.aclForm.subject_type === "role"
              ? <label className="field-control"><span>Role</span><select required value={props.aclForm.role_name} onChange={(event) => props.setAclForm({ ...props.aclForm, role_name: event.currentTarget.value })}>{roleOptions}</select></label>
              : <label className="field-control"><span>Group</span><select required value={props.aclForm.group_id} onChange={(event) => props.setAclForm({ ...props.aclForm, group_id: event.currentTarget.value })}>{groupOptions}</select></label>}
            <TextField label='Condition JSON (for example {"state":"new"})' value={props.aclForm.condition} onChange={(value) => props.setAclForm({ ...props.aclForm, condition: value })} />
            <button className="primary-button" disabled={props.isBusy || !props.tables.length}>Create ACL</button>
          </form>
        </section>
        <section className="panel admin-panel acl-list">
          <PanelHeading icon="☷" kicker="POLICIES" title="Configured ACLs" />
          <div className="acl-rows">
            {props.acls.map((acl) => <div className="acl-row" key={acl.sys_id}>
              <span className={`acl-effect ${acl.effect}`}>{acl.effect}</span>
              <div><strong>{acl.table_name}{acl.field_name ? `.${acl.field_name}` : ""} · {acl.operation}</strong><span>{acl.role_name ? `Role: ${acl.role_name}` : `Group: ${acl.group_name}`}{Object.keys(acl.condition).length ? ` · ${JSON.stringify(acl.condition)}` : " · all records"}</span></div>
            </div>)}
            {!props.acls.length && <div className="empty-state">No ACL policies available.</div>}
          </div>
        </section>
      </div>
      <section className="panel records-panel admin-users">
        <PanelHeading icon="♙" kicker="IDENTITIES" title={`${props.users.length} users · ${props.groups.length} groups`}/>
        <div className="user-chips">{props.users.map((user) => <span key={user.sys_id} className="user-chip">{user.display_name}<small>{user.username}</small></span>)}</div>
      </section>
      {fieldModalOpen && (
        <WorkspaceModal title={`Add field to ${fieldTable}`} onClose={() => { if (!props.isBusy) setFieldModalOpen(false); }}>
          <p className="panel-description">Field names must be unique across the table's inheritance hierarchy, including archived fields.</p>
          <form className="record-form" onSubmit={(event) => void submitFieldCreation(event)}>
            <div className="form-grid two-columns">
              <label className="field-control"><span>Field name</span>
                <input required minLength={2} maxLength={63} pattern="[a-z][a-z0-9_]*" value={fieldDraft.name} onChange={(event) => setFieldDraft({ ...fieldDraft, name: event.currentTarget.value })} placeholder="asset_tag" />
              </label>
              <label className="field-control"><span>Label</span>
                <input required value={fieldDraft.label} onChange={(event) => setFieldDraft({ ...fieldDraft, label: event.currentTarget.value })} placeholder="Asset Tag" />
              </label>
              <label className="field-control"><span>Type</span>
                <select value={fieldDraft.field_type} onChange={(event) => setFieldDraft({ ...fieldDraft, field_type: event.currentTarget.value })}>
                  {["string", "integer", "decimal", "boolean", "uuid", "reference", "choice", "datetime", "date", "json", "journal"].map((type) => <option key={type} value={type}>{type}</option>)}
                </select>
              </label>
              {["string", "journal"].includes(fieldDraft.field_type) && (
                <label className="field-control"><span>Maximum length (optional)</span>
                  <input type="number" min={1} max={100000} step={1} value={fieldDraft.max_length} onChange={(event) => setFieldDraft({ ...fieldDraft, max_length: event.currentTarget.value })} />
                </label>
              )}
              {fieldDraft.field_type === "reference" && (
                <label className="field-control"><span>Reference table</span>
                  <select required value={fieldDraft.reference_table} onChange={(event) => setFieldDraft({ ...fieldDraft, reference_table: event.currentTarget.value })}>
                    <option value="">Select a table…</option>
                    {props.adminTables.map((table) => <option key={table.name} value={table.name}>{table.label} ({table.name})</option>)}
                  </select>
                </label>
              )}
              {fieldDraft.field_type === "choice" && (
                <label className="field-control choice-options-field"><span>Choice options <em>one value=label per line</em></span>
                  <textarea required value={fieldDraft.choices} onChange={(event) => setFieldDraft({ ...fieldDraft, choices: event.currentTarget.value })} placeholder={"new=New\nactive=Active\nretired=Retired"} rows={3} />
                </label>
              )}
            </div>
            <div className="field-draft-options">
              <label className="checkbox-field"><input type="checkbox" checked={fieldDraft.mandatory} onChange={(event) => setFieldDraft({ ...fieldDraft, mandatory: event.currentTarget.checked, read_only: event.currentTarget.checked ? false : fieldDraft.read_only })} /><span>Required</span></label>
              <label className="checkbox-field"><input type="checkbox" checked={fieldDraft.read_only} onChange={(event) => setFieldDraft({ ...fieldDraft, read_only: event.currentTarget.checked, mandatory: event.currentTarget.checked ? false : fieldDraft.mandatory })} /><span>Read-only</span></label>
              <label className="checkbox-field"><input type="checkbox" checked={fieldDraft.is_protected} onChange={(event) => setFieldDraft({ ...fieldDraft, is_protected: event.currentTarget.checked })} /><span>Protect from archive</span></label>
            </div>
            <div className="modal-actions">
              <button className="secondary-button" type="button" onClick={() => setFieldModalOpen(false)} disabled={props.isBusy}>Cancel</button>
              <button className="primary-button" type="submit" disabled={props.isBusy}>{props.isBusy ? "Adding…" : "Add field"}</button>
            </div>
          </form>
        </WorkspaceModal>
      )}
      {createTableOpen && (
        <WorkspaceModal title="Create table" onClose={() => { if (!props.isBusy) setCreateTableOpen(false); }}>
          <p className="panel-description">Create an independent table or select a parent to inherit its fields. Field names must be unique across the inheritance chain.</p>
          <form className="record-form" onSubmit={(event) => void submitTableCreation(event)}>
            <div className="form-grid two-columns">
              <label className="field-control">
                <span>Table name</span>
                <input
                  required
                  minLength={2}
                  maxLength={63}
                  pattern="[a-z][a-z0-9_]*"
                  title="Use 2-63 lowercase letters, digits, or underscores; start with a letter."
                  value={tableDraft.name}
                  onChange={(event) => setTableDraft({ ...tableDraft, name: event.currentTarget.value })}
                  placeholder="u_service_asset"
                />
              </label>
              <label className="field-control"><span>Parent table</span>
                <select value={tableDraft.parent_table} onChange={(event) => setTableDraft({ ...tableDraft, parent_table: event.currentTarget.value })}>
                  <option value="">Independent table</option>
                  {props.adminTables.filter((table) => table.is_extendable).map((table) => <option key={table.name} value={table.name}>{table.label} ({table.name})</option>)}
                </select>
              </label>
              <TextField label="Singular label" value={tableDraft.label} onChange={(value) => setTableDraft({ ...tableDraft, label: value })} required />
              <TextField label="Plural label" value={tableDraft.plural_label} onChange={(value) => setTableDraft({ ...tableDraft, plural_label: value })} required />
            </div>
            <TextField label="Description" value={tableDraft.description} onChange={(value) => setTableDraft({ ...tableDraft, description: value })} />
            <label className="checkbox-field">
              <input type="checkbox" checked={tableDraft.is_extendable} onChange={(event) => setTableDraft({ ...tableDraft, is_extendable: event.currentTarget.checked })} />
              <span>Allow this table to have child tables</span>
            </label>
            <div className="table-fields-editor">
              <div className="records-heading">
                <div><h3>Fields</h3><span>Define fields unique to this table.</span></div>
                <button className="secondary-button compact" type="button" onClick={() => setTableFieldDrafts((fields) => [...fields, {
                  name: "",
                  label: "",
                  field_type: "string",
                  max_length: "",
                  mandatory: false,
                  read_only: false,
                  is_protected: false,
                  reference_table: "",
                  choices: "",
                }])}>＋ Add field</button>
              </div>
              {tableFieldDrafts.map((field, index) => (
                <div className="table-field-draft" key={index}>
                  <div className="form-grid two-columns">
                    <label className="field-control"><span>Field name</span>
                      <input required minLength={2} maxLength={63} pattern="[a-z][a-z0-9_]*" value={field.name} onChange={(event) => updateTableField(index, { name: event.currentTarget.value })} placeholder="asset_tag" />
                    </label>
                    <label className="field-control"><span>Label</span>
                      <input required value={field.label} onChange={(event) => updateTableField(index, { label: event.currentTarget.value })} placeholder="Asset Tag" />
                    </label>
                    <label className="field-control"><span>Type</span>
                      <select value={field.field_type} onChange={(event) => updateTableField(index, { field_type: event.currentTarget.value })}>
                        {["string", "integer", "decimal", "boolean", "uuid", "reference", "choice", "datetime", "date", "json", "journal"].map((type) => <option key={type} value={type}>{type}</option>)}
                      </select>
                    </label>
                    {["string", "journal"].includes(field.field_type) && (
                      <label className="field-control"><span>Maximum length (optional)</span>
                        <input type="number" min={1} max={100000} step={1} value={field.max_length} onChange={(event) => updateTableField(index, { max_length: event.currentTarget.value })} />
                      </label>
                    )}
                    {field.field_type === "reference" && (
                      <label className="field-control"><span>Reference table</span>
                        <select required value={field.reference_table} onChange={(event) => updateTableField(index, { reference_table: event.currentTarget.value })}>
                          <option value="">Select a table…</option>
                          {props.adminTables.map((table) => <option key={table.name} value={table.name}>{table.label} ({table.name})</option>)}
                        </select>
                      </label>
                    )}
                    {field.field_type === "choice" && (
                      <label className="field-control choice-options-field"><span>Choice options <em>one value=label per line</em></span>
                        <textarea required value={field.choices} onChange={(event) => updateTableField(index, { choices: event.currentTarget.value })} placeholder={"new=New\nactive=Active\nretired=Retired"} rows={3} />
                      </label>
                    )}
                  </div>
                  <div className="field-draft-options">
                    <label className="checkbox-field"><input type="checkbox" checked={field.mandatory} onChange={(event) => updateTableField(index, { mandatory: event.currentTarget.checked, read_only: event.currentTarget.checked ? false : field.read_only })} /><span>Required</span></label>
                    <label className="checkbox-field"><input type="checkbox" checked={field.read_only} onChange={(event) => updateTableField(index, { read_only: event.currentTarget.checked, mandatory: event.currentTarget.checked ? false : field.mandatory })} /><span>Read-only</span></label>
                    <label className="checkbox-field"><input type="checkbox" checked={field.is_protected} onChange={(event) => updateTableField(index, { is_protected: event.currentTarget.checked })} /><span>Protect from archive</span></label>
                    <button className="text-button" type="button" onClick={() => setTableFieldDrafts((fields) => fields.filter((_, currentIndex) => currentIndex !== index))} disabled={tableFieldDrafts.length === 1}>Remove field</button>
                  </div>
                </div>
              ))}
            </div>
            <div className="modal-actions">
              <button className="secondary-button" type="button" onClick={() => setCreateTableOpen(false)} disabled={props.isBusy}>Cancel</button>
              <button className="primary-button" type="submit" disabled={props.isBusy}>{props.isBusy ? "Creating…" : "Create table"}</button>
            </div>
          </form>
        </WorkspaceModal>
      )}
    </>
  );
}

function PanelHeading({ icon, kicker, title }: { icon: string; kicker: string; title: string }) {
  return <div className="panel-heading"><div className="panel-icon api-icon" aria-hidden="true">{icon}</div><div><div className="panel-kicker">{kicker}</div><h2>{title}</h2></div></div>;
}

function ServiceRow({ name, symbol, state, label }: { name: string; symbol: string; state: string; label: string }) {
  return <div className="service-row"><div className="service-name"><span className={`service-symbol ${symbol === "API" ? "api-symbol" : "db-symbol"}`}>{symbol}</span><span>{name}</span></div><span className={`service-state ${state}`}>{label}</span></div>;
}

function TextField({
  label,
  value,
  onChange,
  type = "text",
  required = false,
  autoComplete,
  minLength,
}: {
  label: string;
  value: string;
  onChange: (value: string) => void;
  type?: string;
  required?: boolean;
  autoComplete?: string;
  minLength?: number;
}) {
  return <label className="field-control"><span>{label}</span><input type={type} value={value} onChange={(event) => onChange(event.currentTarget.value)} required={required} autoComplete={autoComplete} minLength={minLength} /></label>;
}

function MetadataField({
  field,
  value,
  onChange,
  multiline = false,
}: {
  field: Field;
  value: string;
  onChange: (value: string) => void;
  multiline?: boolean;
}) {
  const label = <span>{field.label}{field.mandatory && <em>Required</em>}</span>;
  if (field.field_type === "choice") {
    return <label className="field-control">{label}<select required={field.mandatory} value={value} onChange={(event) => onChange(event.currentTarget.value)}><option value="">Select…</option>{field.choices.map((choice) => <option key={choice.value} value={choice.value}>{choice.label}</option>)}</select></label>;
  }
  if (field.field_type === "boolean") {
    return <label className="field-control">{label}<select required={field.mandatory} value={value} onChange={(event) => onChange(event.currentTarget.value)}><option value="">Select…</option><option value="true">True</option><option value="false">False</option></select></label>;
  }
  const inputType = field.field_type === "integer" || field.field_type === "decimal" ? "number"
    : field.field_type === "date" ? "date"
      : field.field_type === "datetime" ? "datetime-local"
        : "text";
  const placeholder = field.field_type === "reference" ? `UUID of ${field.reference_table ?? "record"}`
    : field.field_type === "json" ? '{"key":"value"}'
      : field.field_type === "integer" || field.field_type === "decimal" ? undefined
        : undefined;
  if (multiline) {
    return <label className="field-control">{label}<textarea value={value} onChange={(event) => onChange(event.currentTarget.value)} required={field.mandatory} maxLength={field.max_length ?? undefined} placeholder={placeholder} rows={field.field_type === "json" ? 5 : 3} /></label>;
  }
  return <label className="field-control">{label}<input type={inputType} value={value} onChange={(event) => onChange(event.currentTarget.value)} required={field.mandatory} maxLength={field.max_length ?? undefined} step={field.field_type === "decimal" ? "any" : undefined} placeholder={placeholder} /></label>;
}

function InlineMetadataField({
  field,
  value,
  onChange,
}: {
  field: Field;
  value: string;
  onChange: (value: string) => void;
}) {
  if (field.field_type === "choice" || field.field_type === "boolean") {
    return (
      <select
        className="inline-edit-control"
        aria-label={field.label}
        required={field.mandatory}
        value={value}
        onChange={(event) => onChange(event.currentTarget.value)}
      >
        <option value="">Select…</option>
        {field.field_type === "choice"
          ? field.choices.map((choice) => <option key={choice.value} value={choice.value}>{choice.label}</option>)
          : <><option value="true">True</option><option value="false">False</option></>}
      </select>
    );
  }
  if (field.field_type === "json") {
    return (
      <textarea
        className="inline-edit-control inline-edit-json"
        aria-label={field.label}
        required={field.mandatory}
        rows={2}
        value={value}
        onChange={(event) => onChange(event.currentTarget.value)}
      />
    );
  }
  const inputType = field.field_type === "integer" || field.field_type === "decimal" ? "number"
    : field.field_type === "date" ? "date"
      : field.field_type === "datetime" ? "datetime-local"
        : "text";
  return (
    <input
      className="inline-edit-control"
      aria-label={field.label}
      type={inputType}
      required={field.mandatory}
      maxLength={field.max_length ?? undefined}
      step={field.field_type === "decimal" ? "any" : undefined}
      placeholder={field.field_type === "reference" ? `UUID of ${field.reference_table ?? "record"}` : undefined}
      value={value}
      onChange={(event) => onChange(event.currentTarget.value)}
    />
  );
}

function editorValue(field: Field, value: unknown): string {
  if (value === null || value === undefined) return "";
  if (field.field_type === "datetime") {
    const date = new Date(String(value));
    if (Number.isNaN(date.getTime())) return "";
    const localDate = new Date(date.getTime() - date.getTimezoneOffset() * 60_000);
    return localDate.toISOString().slice(0, 16);
  }
  if (field.field_type === "json") return JSON.stringify(value, null, 2);
  return String(value);
}

function parseEditorValue(field: Field, value: string): unknown {
  if (value === "") return null;
  if (field.field_type === "integer") {
    const parsed = Number(value);
    if (!Number.isInteger(parsed)) throw new Error(`${field.label} must be a whole number.`);
    return parsed;
  }
  if (field.field_type === "decimal") {
    const parsed = Number(value);
    if (!Number.isFinite(parsed)) throw new Error(`${field.label} must be a number.`);
    return parsed;
  }
  if (field.field_type === "boolean") return value === "true";
  if (field.field_type === "json") return JSON.parse(value) as unknown;
  if (field.field_type === "datetime") {
    const parsed = new Date(value);
    if (Number.isNaN(parsed.getTime())) throw new Error(`${field.label} must be a valid date and time.`);
    return parsed.toISOString();
  }
  return value;
}

function recordTitle(record: RecordView, schema: TableSchema | null, visibleFields: string[]): string {
  const visible = new Set(visibleFields);
  const primary = ["number", "name", "title", "source"]
    .filter((field) => visible.has(field))
    .map((field) => record.data[field])
    .find((value) => value !== null && value !== undefined && String(value).trim());
  const summary = visible.has("short_description") ? record.data.short_description : null;
  const title = primary === undefined ? record.sys_id.slice(0, 8) : String(primary);
  return summary && String(summary) !== title ? `${title} · ${summary}` : `${schema?.label ?? "Record"} ${title}`;
}

function displayValue(value: unknown): string {
  if (value === null || value === undefined) return "—";
  if (typeof value === "object") return JSON.stringify(value);
  return String(value);
}

export default App;
