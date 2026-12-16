// Canvas Fields panel (D019 / DM3): the declared data model beside the page.
// Drag a leaf onto the page to bind a Field, an array to create a Repeat, or
// press Enter on the focused row (the host plans the repeat chain and commits
// one edit). Presentation only: every gesture posts an intent, the host owns
// the IR. The panel is not a drag-only surface: keyboard insert is first-class.
import {
  KeyboardEvent,
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import {
  MODEL_MIME,
  ModelDragPayload,
  ModelSourceTree,
  ModelTreeNode,
  dragPayloadFor,
} from "../../../src/modelTree";
import { t } from "./strings";

export interface FieldsPanelProps {
  sources: ModelSourceTree[];
  /** Keyboard / double-click insert (the host resolves the current scope). */
  onInsertField(path: string): void;
  onInsertCollection(path: string): void;
  /** The canvas reads the active payload during dragover/drop. */
  onDragPayload(payload: ModelDragPayload | undefined): void;
  /** Empty state: open the model import command. */
  onImport(): void;
}

interface Row {
  key: string;
  source: ModelSourceTree;
  node?: ModelTreeNode;
  depth: number;
  expandable: boolean;
  expanded: boolean;
  parentKey?: string;
}

function matchesQuery(node: ModelTreeNode, query: string): boolean {
  const haystack = [node.name, node.label, node.modelPath, node.description]
    .filter((value): value is string => typeof value === "string")
    .join("\n")
    .toLowerCase();
  return haystack.includes(query);
}

/** The paths that stay visible for a query (a match or one of its ancestors). */
function visiblePaths(sources: ModelSourceTree[], query: string): Set<string> | undefined {
  const needle = query.trim().toLowerCase();
  if (!needle) {
    return undefined;
  }
  const visible = new Set<string>();
  const walk = (node: ModelTreeNode): boolean => {
    let childHit = false;
    for (const child of node.children ?? []) {
      if (walk(child)) {
        childHit = true;
      }
    }
    const hit = childHit || matchesQuery(node, needle);
    if (hit) {
      visible.add(`${node.sourceId}:${node.modelPath}`);
    }
    return hit;
  };
  for (const source of sources) {
    walk(source.root);
  }
  return visible;
}

export function FieldsPanel(props: FieldsPanelProps) {
  const [query, setQuery] = useState("");
  const [collapsed, setCollapsed] = useState<Set<string>>(new Set());
  const [activeKey, setActiveKey] = useState<string | undefined>(undefined);
  const treeRef = useRef<HTMLDivElement | null>(null);

  const visible = useMemo(
    () => visiblePaths(props.sources, query),
    [props.sources, query]
  );

  const { rows, nodes, parents } = useMemo(() => {
    const rows: Row[] = [];
    const nodes = new Map<string, ModelTreeNode>();
    const parents = new Map<string, string | undefined>();
    const isVisible = (key: string): boolean => !visible || visible.has(key);
    for (const source of props.sources) {
      const sourceKey = `source:${source.id}`;
      const sourceVisible = visible
        ? visible.has(`${source.id}:${source.root.modelPath}`)
        : true;
      if (!sourceVisible) {
        continue;
      }
      const sourceExpanded = visible ? true : !collapsed.has(sourceKey);
      rows.push({
        key: sourceKey,
        source,
        depth: 0,
        expandable: true,
        expanded: sourceExpanded,
        parentKey: undefined,
      });
      parents.set(sourceKey, undefined);
      if (!sourceExpanded) {
        continue;
      }
      const walk = (node: ModelTreeNode, depth: number, parentKey: string): void => {
        const key = `${node.sourceId}:${node.modelPath}`;
        if (!isVisible(key)) {
          return;
        }
        const expandable = (node.children?.length ?? 0) > 0;
        const expanded = visible ? true : expandable && !collapsed.has(key);
        rows.push({ key, source, node, depth, expandable, expanded, parentKey });
        nodes.set(key, node);
        parents.set(key, parentKey);
        if (expanded) {
          for (const child of node.children ?? []) {
            walk(child, depth + 1, key);
          }
        }
      };
      walk(source.root, 1, sourceKey);
    }
    return { rows, nodes, parents };
  }, [props.sources, visible, collapsed]);

  const rowKeys = rows.map((row) => row.key).join("\u0000");

  useEffect(() => {
    if (rows.length === 0) {
      setActiveKey(undefined);
      return;
    }
    setActiveKey((current) =>
      current && rows.some((row) => row.key === current) ? current : rows[0].key
    );
    // The row identity list is the dependency; the array itself is rebuilt.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [rowKeys]);

  const focusRow = useCallback((key: string | undefined): void => {
    if (!key) {
      return;
    }
    setActiveKey(key);
    const el = treeRef.current?.querySelector<HTMLElement>(
      `[data-rs-model-row="${CSS.escape(key)}"]`
    );
    el?.focus();
  }, []);

  const toggle = useCallback((key: string): void => {
    setCollapsed((current) => {
      const next = new Set(current);
      if (next.has(key)) {
        next.delete(key);
      } else {
        next.add(key);
      }
      return next;
    });
  }, []);

  const insertNode = useCallback(
    (node: ModelTreeNode | undefined): void => {
      if (!node) {
        return;
      }
      if (node.kind === "object") {
        return;
      }
      if (node.kind === "array") {
        props.onInsertCollection(node.modelPath);
      } else {
        props.onInsertField(node.modelPath);
      }
    },
    [props]
  );

  const onTreeKeyDown = (event: KeyboardEvent<HTMLDivElement>): void => {
    const rowEl = (event.target as HTMLElement | null)?.closest<HTMLElement>(
      '[role="treeitem"]'
    );
    const key = rowEl?.getAttribute("data-rs-model-row") ?? activeKey;
    if (!key) {
      return;
    }
    const index = rows.findIndex((row) => row.key === key);
    if (index < 0) {
      return;
    }
    const row = rows[index];
    switch (event.key) {
      case "ArrowDown":
        event.preventDefault();
        focusRow(rows[Math.min(rows.length - 1, index + 1)]?.key);
        return;
      case "ArrowUp":
        event.preventDefault();
        focusRow(rows[Math.max(0, index - 1)]?.key);
        return;
      case "Home":
        event.preventDefault();
        focusRow(rows[0]?.key);
        return;
      case "End":
        event.preventDefault();
        focusRow(rows[rows.length - 1]?.key);
        return;
      case "ArrowRight":
        event.preventDefault();
        if (row.expandable && !row.expanded) {
          toggle(row.key);
        }
        return;
      case "ArrowLeft":
        event.preventDefault();
        if (row.expandable && row.expanded) {
          toggle(row.key);
        } else {
          focusRow(row.parentKey);
        }
        return;
      case "Enter":
        event.preventDefault();
        insertNode(row.node);
        return;
      case " ":
        event.preventDefault();
        if (row.expandable) {
          toggle(row.key);
        } else {
          insertNode(row.node);
        }
        return;
      default:
        return;
    }
  };

  return (
    <aside className="rs-fields" aria-label={t("fieldsTitle")}>
      <div className="rs-fields-head">
        <span className="rs-fields-title">{t("fieldsTitle")}</span>
        <span className="rs-fields-count" aria-hidden="true">
          {props.sources.length}
        </span>
      </div>
      <input
        className="rs-fields-search"
        type="search"
        value={query}
        placeholder={t("fieldsSearch")}
        aria-label={t("fieldsSearch")}
        onChange={(event) => setQuery(event.target.value)}
      />
      {props.sources.length === 0 ? (
        <div className="rs-fields-empty">
          <p>{t("fieldsEmpty")}</p>
          <button type="button" className="rs-fields-import" onClick={props.onImport}>
            {t("fieldsImport")}
          </button>
        </div>
      ) : (
        <div
          ref={treeRef}
          className="rs-fields-tree"
          role="tree"
          aria-label={t("fieldsTree")}
          onKeyDown={onTreeKeyDown}
        >
          {rows.map((row) => {
            const isSource = !row.node;
            const node = row.node;
            const label = isSource
              ? `${row.source.id} — ${row.source.kind}`
              : node?.label?.trim() || node?.name || "";
            const payload = node ? dragPayloadFor(node) : undefined;
            const active = row.key === activeKey;
            return (
              <div
                key={row.key}
                role="treeitem"
                aria-level={row.depth + 1}
                aria-expanded={row.expandable ? row.expanded : undefined}
                aria-selected={active}
                tabIndex={active ? 0 : -1}
                data-rs-model-row={row.key}
                data-rs-model-path={node?.modelPath}
                data-rs-model-kind={node?.kind ?? "source"}
                className={`rs-fields-row${isSource ? " rs-fields-row--source" : ""}${
                  node?.kind === "array" ? " rs-fields-row--array" : ""
                }`}
                style={{ paddingLeft: `${8 + row.depth * 14}px` }}
                draggable={payload !== undefined}
                onFocus={() => setActiveKey(row.key)}
                onClick={() => {
                  setActiveKey(row.key);
                  if (row.expandable) {
                    toggle(row.key);
                  }
                }}
                onDoubleClick={() => insertNode(node)}
                onDragStart={(event) => {
                  if (!payload) {
                    return;
                  }
                  event.dataTransfer.effectAllowed = "copy";
                  event.dataTransfer.setData(MODEL_MIME, JSON.stringify(payload));
                  event.dataTransfer.setData("text/plain", payload.path);
                  props.onDragPayload(payload);
                }}
                onDragEnd={() => props.onDragPayload(undefined)}
              >
                <span className="rs-fields-twisty" aria-hidden="true">
                  {row.expandable ? (row.expanded ? "▾" : "▸") : "·"}
                </span>
                <span className="rs-fields-name">{label}</span>
                <span className="rs-fields-kind" aria-hidden="true">
                  {isSource ? row.source.kind : node?.kind}
                </span>
              </div>
            );
          })}
        </div>
      )}
      <p className="rs-fields-hint">{t("fieldsHint")}</p>
    </aside>
  );
}
