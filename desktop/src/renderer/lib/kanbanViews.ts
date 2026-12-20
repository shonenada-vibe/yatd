import {
  KANBAN_DIMENSIONS,
  type KanbanDimension,
  type KanbanSubGroup,
  VALID_KANBAN_DIMENSIONS,
} from "./kanban";
import type { PriorityFilter, TaskSortOption, TaskStatusFilter } from "./tasks";

export interface KanbanViewConfig {
  dimension: KanbanDimension;
  subGroup: KanbanSubGroup;
  showDone: boolean;
  hideEmpty: boolean;
  flattenSubtasks: boolean;
  searchQuery: string;
  projectFilter: string;
  statusFilter: TaskStatusFilter;
  priorityFilter: PriorityFilter;
  agentFilter: string;
  sortBy: TaskSortOption;
}

export interface KanbanSavedView {
  id: string;
  name: string;
  config: KanbanViewConfig;
}

export const SAVED_VIEWS_STORAGE_KEY = "yatd.kanban.savedViews";
export const ACTIVE_SAVED_VIEW_STORAGE_KEY = "yatd.kanban.activeViewId";

const VALID_STATUS_FILTERS: TaskStatusFilter[] = [
  "all",
  "needs_me",
  "Open",
  "Ready",
  "Started",
  "Blocked",
  "Review",
];

const VALID_PRIORITY_FILTERS: PriorityFilter[] = ["all", "High", "Medium", "Low", "none"];

const VALID_SORT_OPTIONS: TaskSortOption[] = [
  "smart",
  "updated_desc",
  "started_desc",
  "started_asc",
  "created_desc",
  "created_asc",
  "priority_asc",
  "project_asc",
  "title_asc",
];

export function createDefaultViewConfig(
  overrides: Partial<KanbanViewConfig> = {},
): KanbanViewConfig {
  const dimension = overrides.dimension ?? "status";
  const rawSubGroup = overrides.subGroup ?? "none";
  const subGroup: KanbanSubGroup = rawSubGroup === dimension ? "none" : rawSubGroup;
  return {
    dimension,
    subGroup,
    showDone: overrides.showDone ?? true,
    hideEmpty: overrides.hideEmpty ?? false,
    flattenSubtasks: overrides.flattenSubtasks ?? false,
    searchQuery: overrides.searchQuery ?? "",
    projectFilter: overrides.projectFilter ?? "all",
    statusFilter: overrides.statusFilter ?? "all",
    priorityFilter: overrides.priorityFilter ?? "all",
    agentFilter: overrides.agentFilter ?? "all",
    sortBy: overrides.sortBy ?? "smart",
  };
}

export const DEFAULT_SAVED_VIEWS: KanbanSavedView[] = [
  {
    id: "preset-status",
    name: "Status Board",
    config: createDefaultViewConfig({
      dimension: "status",
      subGroup: "none",
      showDone: true,
      hideEmpty: false,
    }),
  },
  {
    id: "preset-project",
    name: "By Project",
    config: createDefaultViewConfig({
      dimension: "project",
      subGroup: "none",
      showDone: false,
      hideEmpty: false,
    }),
  },
  {
    id: "preset-schedule",
    name: "Schedule",
    config: createDefaultViewConfig({
      dimension: "schedule",
      subGroup: "none",
      showDone: true,
      hideEmpty: false,
    }),
  },
  {
    id: "preset-needs-me",
    name: "Needs Me",
    config: createDefaultViewConfig({
      dimension: "project",
      subGroup: "none",
      statusFilter: "needs_me",
      showDone: false,
      hideEmpty: true,
    }),
  },
  {
    id: "preset-agent",
    name: "By Agent",
    config: createDefaultViewConfig({
      dimension: "agent",
      subGroup: "status",
      showDone: false,
      hideEmpty: true,
    }),
  },
];

export function sanitizeViewConfig(raw: unknown): KanbanViewConfig {
  if (!raw || typeof raw !== "object") {
    return createDefaultViewConfig();
  }
  const obj = raw as Record<string, unknown>;
  const dimension: KanbanDimension =
    typeof obj.dimension === "string" &&
    VALID_KANBAN_DIMENSIONS.includes(obj.dimension as KanbanDimension)
      ? (obj.dimension as KanbanDimension)
      : "status";
  const rawSubGroup = obj.subGroup;
  const subGroup: KanbanSubGroup =
    rawSubGroup === "none"
      ? "none"
      : typeof rawSubGroup === "string" &&
          VALID_KANBAN_DIMENSIONS.includes(rawSubGroup as KanbanDimension) &&
          rawSubGroup !== dimension
        ? (rawSubGroup as KanbanDimension)
        : "none";

  const statusFilter: TaskStatusFilter =
    typeof obj.statusFilter === "string" &&
    VALID_STATUS_FILTERS.includes(obj.statusFilter as TaskStatusFilter)
      ? (obj.statusFilter as TaskStatusFilter)
      : "all";

  const priorityFilter: PriorityFilter =
    typeof obj.priorityFilter === "string" &&
    VALID_PRIORITY_FILTERS.includes(obj.priorityFilter as PriorityFilter)
      ? (obj.priorityFilter as PriorityFilter)
      : "all";

  const sortBy: TaskSortOption =
    typeof obj.sortBy === "string" &&
    VALID_SORT_OPTIONS.includes(obj.sortBy as TaskSortOption)
      ? (obj.sortBy as TaskSortOption)
      : "smart";

  return {
    dimension,
    subGroup,
    showDone: typeof obj.showDone === "boolean" ? obj.showDone : true,
    hideEmpty: typeof obj.hideEmpty === "boolean" ? obj.hideEmpty : false,
    flattenSubtasks: typeof obj.flattenSubtasks === "boolean" ? obj.flattenSubtasks : false,
    searchQuery: typeof obj.searchQuery === "string" ? obj.searchQuery : "",
    projectFilter:
      typeof obj.projectFilter === "string" && obj.projectFilter.length > 0
        ? obj.projectFilter
        : "all",
    statusFilter,
    priorityFilter,
    agentFilter:
      typeof obj.agentFilter === "string" && obj.agentFilter.length > 0
        ? obj.agentFilter
        : "all",
    sortBy,
  };
}

export function loadSavedViews(storage?: Storage): KanbanSavedView[] {
  const store = storage ?? (typeof window !== "undefined" ? window.localStorage : undefined);
  if (!store) return DEFAULT_SAVED_VIEWS.map((v) => ({ ...v, config: { ...v.config } }));
  try {
    const raw = store.getItem(SAVED_VIEWS_STORAGE_KEY);
    if (!raw) {
      return DEFAULT_SAVED_VIEWS.map((v) => ({ ...v, config: { ...v.config } }));
    }
    const parsed = JSON.parse(raw) as unknown;
    if (!Array.isArray(parsed)) {
      return DEFAULT_SAVED_VIEWS.map((v) => ({ ...v, config: { ...v.config } }));
    }
    const valid: KanbanSavedView[] = [];
    const seenIds = new Set<string>();
    for (const item of parsed) {
      if (!item || typeof item !== "object") continue;
      const rec = item as Record<string, unknown>;
      const id = typeof rec.id === "string" ? rec.id.trim() : "";
      const name = typeof rec.name === "string" ? rec.name.trim() : "";
      if (!id || !name || seenIds.has(id)) continue;
      seenIds.add(id);
      valid.push({
        id,
        name,
        config: sanitizeViewConfig(rec.config),
      });
    }
    return valid;
  } catch {
    return DEFAULT_SAVED_VIEWS.map((v) => ({ ...v, config: { ...v.config } }));
  }
}

export function saveSavedViews(views: KanbanSavedView[], storage?: Storage): void {
  const store = storage ?? (typeof window !== "undefined" ? window.localStorage : undefined);
  if (!store) return;
  try {
    store.setItem(SAVED_VIEWS_STORAGE_KEY, JSON.stringify(views));
  } catch {
    // Ignore storage failures
  }
}

export function loadActiveSavedViewId(views: KanbanSavedView[], storage?: Storage): string | null {
  const store = storage ?? (typeof window !== "undefined" ? window.localStorage : undefined);
  if (!store) return views[0]?.id ?? null;
  try {
    const raw = store.getItem(ACTIVE_SAVED_VIEW_STORAGE_KEY);
    if (raw === "") return null;
    if (raw && views.some((v) => v.id === raw)) {
      return raw;
    }
  } catch {
    // Ignore storage failures
  }
  return views[0]?.id ?? null;
}

export function saveActiveSavedViewId(id: string | null, storage?: Storage): void {
  const store = storage ?? (typeof window !== "undefined" ? window.localStorage : undefined);
  if (!store) return;
  try {
    store.setItem(ACTIVE_SAVED_VIEW_STORAGE_KEY, id ?? "");
  } catch {
    // Ignore storage failures
  }
}

export function areViewConfigsEqual(a: KanbanViewConfig, b: KanbanViewConfig): boolean {
  return (
    a.dimension === b.dimension &&
    a.subGroup === b.subGroup &&
    a.showDone === b.showDone &&
    a.hideEmpty === b.hideEmpty &&
    a.flattenSubtasks === b.flattenSubtasks &&
    a.searchQuery.trim() === b.searchQuery.trim() &&
    a.projectFilter === b.projectFilter &&
    a.statusFilter === b.statusFilter &&
    a.priorityFilter === b.priorityFilter &&
    a.agentFilter === b.agentFilter &&
    a.sortBy === b.sortBy
  );
}

function dimensionLabel(dim: KanbanDimension): string {
  return KANBAN_DIMENSIONS.find((d) => d.value === dim)?.label ?? dim;
}

export function suggestViewName(
  config: KanbanViewConfig,
  projectNameMap: Map<string, string>,
): string {
  const parts: string[] = [];
  if (config.projectFilter !== "all") {
    const pName = projectNameMap.get(config.projectFilter);
    if (pName) parts.push(pName);
  }
  if (config.statusFilter === "needs_me") {
    parts.push("Needs Me");
  } else if (config.statusFilter !== "all") {
    parts.push(config.statusFilter);
  }
  if (config.priorityFilter !== "all") {
    parts.push(config.priorityFilter === "none" ? "No Priority" : `${config.priorityFilter} Pri`);
  }
  if (config.agentFilter !== "all") {
    parts.push(
      config.agentFilter === "__any__"
        ? "With Agent"
        : config.agentFilter === "__none__"
          ? "No Agent"
          : config.agentFilter,
    );
  }

  const dimPart =
    config.subGroup !== "none"
      ? `${dimensionLabel(config.dimension)} × ${dimensionLabel(config.subGroup)}`
      : `${dimensionLabel(config.dimension)} Board`;

  if (parts.length === 0) {
    return dimPart;
  }
  return `${parts.slice(0, 2).join(" · ")} (${dimensionLabel(config.dimension)})`;
}

export function createSavedView(
  views: KanbanSavedView[],
  name: string,
  config: KanbanViewConfig,
  id?: string,
): { views: KanbanSavedView[]; created: KanbanSavedView } {
  const trimmed = name.trim() || "Untitled View";
  const created: KanbanSavedView = {
    id: id ?? `view-${Date.now()}-${Math.random().toString(36).slice(2, 7)}`,
    name: trimmed,
    config: createDefaultViewConfig(config),
  };
  return {
    views: [...views, created],
    created,
  };
}

export function updateSavedViewConfig(
  views: KanbanSavedView[],
  id: string,
  config: KanbanViewConfig,
): KanbanSavedView[] {
  return views.map((v) =>
    v.id === id ? { ...v, config: createDefaultViewConfig(config) } : v,
  );
}

export function renameSavedView(
  views: KanbanSavedView[],
  id: string,
  newName: string,
): KanbanSavedView[] {
  const trimmed = newName.trim();
  if (!trimmed) return views;
  return views.map((v) => (v.id === id ? { ...v, name: trimmed } : v));
}

export function duplicateSavedView(
  views: KanbanSavedView[],
  id: string,
  newId?: string,
): { views: KanbanSavedView[]; duplicated: KanbanSavedView | null } {
  const idx = views.findIndex((v) => v.id === id);
  if (idx === -1) return { views, duplicated: null };
  const source = views[idx];
  const duplicated: KanbanSavedView = {
    id: newId ?? `view-${Date.now()}-${Math.random().toString(36).slice(2, 7)}`,
    name: `${source.name} (Copy)`,
    config: createDefaultViewConfig(source.config),
  };
  const next = [...views];
  next.splice(idx + 1, 0, duplicated);
  return { views: next, duplicated };
}

export function deleteSavedView(views: KanbanSavedView[], id: string): KanbanSavedView[] {
  return views.filter((v) => v.id !== id);
}
