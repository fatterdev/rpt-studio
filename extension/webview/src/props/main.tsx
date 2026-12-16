import { useEffect, useMemo, useRef, useState, type RefObject } from "react";
import { createRoot } from "react-dom/client";
import { BlockFieldDef } from "../../../src/blocks";
import {
  EditorUnit,
  groupProps,
  isEditorUnit,
  mmToUnit,
  unitStep,
  unitToMm,
} from "../../../src/propsModel";
import { propsSectionLabel } from "../../../src/blockCopy";
import { resolveLocale, type Locale } from "../../../src/i18n";
import { ModelFieldSuggestion, defaultAlias } from "../../../src/modelTree";
import { setPropsLocale, t } from "./strings";
import "../shared/tokens.css";
import "./styles.css";

declare function acquireVsCodeApi(): {
  postMessage(message: unknown): void;
};
const vscode = acquireVsCodeApi();

interface SelectionMsg {
  type: "selection";
  id: string | null;
  componentType?: string;
  fields?: Record<string, BlockFieldDef>;
  values?: Record<string, unknown>;
  focusFirst?: boolean;
  /** Props autocomplete (WP27b): declared/bound scalar paths. */
  fieldPaths?: string[];
  /** Props autocomplete (WP27b): repeat collection paths already in use. */
  collectionPaths?: string[];
  /** DM3: scope-aware model fields for the rich picker. */
  modelFields?: ModelFieldSuggestion[];
  modelCollections?: ModelFieldSuggestion[];
  /** Props unit conversion (WP30): millimetre values display in this unit. */
  editorUnit?: string;
  /** UI locale (D017 / WP31). */
  locale?: string;
  /** D020 / WP33: the reportset image assets (picker list). */
  assets?: AssetChoice[];
}

interface FocusMsg {
  type: "focus";
}

/** D020 / WP33: one reportset image in the picker (host-computed). */
interface AssetChoice {
  path: string;
  name: string;
  bytes: number;
  format: string;
  pdfSafe: boolean;
  thumbnail?: string;
}

interface SelectionState {
  id: string | null;
  componentType: string | null;
  fields: Record<string, BlockFieldDef>;
  values: Record<string, unknown>;
  focusFirst: boolean;
  fieldPaths: string[];
  collectionPaths: string[];
  modelFields: ModelFieldSuggestion[];
  modelCollections: ModelFieldSuggestion[];
  editorUnit: EditorUnit;
  locale: Locale;
  assets: AssetChoice[];
}

const EMPTY: SelectionState = {
  id: null,
  componentType: null,
  fields: {},
  values: {},
  focusFirst: false,
  fieldPaths: [],
  collectionPaths: [],
  modelFields: [],
  modelCollections: [],
  editorUnit: "mm",
  locale: resolveLocale(typeof navigator === "undefined" ? "en" : navigator.language),
  assets: [],
};

// Text props that get an autocomplete datalist, mapped to the suggestion array
// the host sends with the selection (WP27b).
const SUGGESTION_LISTS: Record<string, "fieldPaths" | "collectionPaths"> = {
  fieldPath: "fieldPaths",
  collectionPath: "collectionPaths",
};

interface PathComboboxProps {
  id: string;
  value: string;
  options: ModelFieldSuggestion[];
  inputRef?: RefObject<HTMLInputElement | null>;
  autoFocus?: boolean;
  onChange(value: string): void;
  onSelect(option: ModelFieldSuggestion): void;
}

// DM3 rich path picker: a combobox over the scoped model suggestions, with the
// type/label of every path. The typed value stays free-form (a manual path is
// always allowed); the datalist fallback below covers model-less documents.
function PathCombobox(props: PathComboboxProps) {
  const [open, setOpen] = useState(false);
  const [active, setActive] = useState(0);
  const wrapRef = useRef<HTMLDivElement | null>(null);
  const listId = `${props.id}-model-listbox`;

  const filtered = useMemo(() => {
    const needle = props.value.trim().toLowerCase();
    const matches = needle
      ? props.options.filter((option) =>
          [option.path, option.label, option.type, option.description]
            .filter((value): value is string => typeof value === "string")
            .join(" ")
            .toLowerCase()
            .includes(needle)
        )
      : props.options;
    return matches.slice(0, 200);
  }, [props.options, props.value]);

  const activeIndex = Math.min(active, Math.max(0, filtered.length - 1));
  const activeOption = filtered[activeIndex];
  const select = (option: ModelFieldSuggestion | undefined): void => {
    if (!option) {
      return;
    }
    setOpen(false);
    props.onSelect(option);
  };

  return (
    <div className="rs-combo" ref={wrapRef}>
      <input
        ref={props.inputRef}
        type="text"
        role="combobox"
        aria-autocomplete="list"
        aria-expanded={open}
        aria-controls={open ? listId : undefined}
        aria-activedescendant={
          open && activeOption ? `${listId}-${activeIndex}` : undefined
        }
        autoFocus={props.autoFocus}
        value={props.value}
        onChange={(event) => {
          props.onChange(event.target.value);
          setOpen(true);
          setActive(0);
        }}
        onFocus={() => setOpen(true)}
        onBlur={(event) => {
          const next = event.relatedTarget as Node | null;
          if (next && wrapRef.current?.contains(next)) {
            return;
          }
          setOpen(false);
        }}
        onKeyDown={(event) => {
          if (event.key === "ArrowDown") {
            event.preventDefault();
            setOpen(true);
            setActive(Math.min(Math.max(0, filtered.length - 1), activeIndex + 1));
            return;
          }
          if (event.key === "ArrowUp") {
            event.preventDefault();
            setActive(Math.max(0, activeIndex - 1));
            return;
          }
          if (event.key === "Enter") {
            if (open) {
              event.preventDefault();
              select(activeOption);
            }
            return;
          }
          if (event.key === "Escape") {
            event.preventDefault();
            setOpen(false);
            return;
          }
          if (event.key === "Tab") {
            setOpen(false);
          }
        }}
      />
      {open && filtered.length > 0 ? (
        <ul
          id={listId}
          className="rs-combo-list"
          role="listbox"
          aria-label={t("pathOptions")}
        >
          {filtered.map((option, index) => (
            <li
              key={`${option.path}-${index}`}
              id={`${listId}-${index}`}
              role="option"
              aria-selected={index === activeIndex}
              className={`rs-combo-option${
                index === activeIndex ? " rs-combo-option--active" : ""
              }`}
              onMouseDown={(event) => {
                event.preventDefault();
                select(option);
              }}
              onMouseEnter={() => setActive(index)}
            >
              <span className="rs-combo-path">{option.path}</span>
              <span className="rs-combo-meta">
                {option.type}
                {option.label ? ` · ${option.label}` : ""}
              </span>
            </li>
          ))}
        </ul>
      ) : null}
    </div>
  );
}

// D020 / WP33: the image-source picker. The value stays a free-form text field
// (a manual path or a data: URI is always allowed); the buttons route to the
// host commands, and the current asset shows its thumbnail/size/PDF safety.
function humanBytes(bytes: number): string {
  if (bytes < 1024) {
    return `${bytes} B`;
  }
  const kb = bytes / 1024;
  if (kb < 1024) {
    return `${kb.toFixed(kb < 10 ? 1 : 0)} KB`;
  }
  return `${(kb / 1024).toFixed(1)} MB`;
}

interface AssetFieldProps {
  id: string;
  value: string;
  choices: AssetChoice[];
  inputRef?: RefObject<HTMLInputElement | null>;
  autoFocus?: boolean;
  onChange(value: string): void;
}

function AssetField(props: AssetFieldProps) {
  const current = props.choices.find((choice) => choice.path === props.value);
  const listId = `${props.id}-asset-list`;
  const send = (command: "add" | "replace" | "reveal" | "delete"): void => {
    vscode.postMessage({
      type: "assetCommand",
      command,
      id: props.id,
      ...(current ? { source: current.path } : {}),
    });
  };
  return (
    <div className="rs-asset">
      <input
        ref={props.inputRef}
        type="text"
        list={listId}
        autoFocus={props.autoFocus}
        value={props.value}
        onChange={(event) => props.onChange(event.target.value)}
      />
      <datalist id={listId}>
        {props.choices.map((choice) => (
          <option key={choice.path} value={choice.path}>
            {choice.name}
          </option>
        ))}
      </datalist>
      <div className="rs-asset-actions">
        <button type="button" onClick={() => send(current ? "replace" : "add")}>
          {current ? t("assetReplace") : t("assetChoose")}
        </button>
        {current ? (
          <button type="button" onClick={() => send("reveal")}>
            {t("assetReveal")}
          </button>
        ) : null}
        {current ? (
          <button type="button" onClick={() => send("delete")}>
            {t("assetDelete")}
          </button>
        ) : null}
      </div>
      {current ? (
        <div className="rs-asset-current">
          {current.thumbnail ? (
            <img src={current.thumbnail} alt="" />
          ) : (
            <span className="rs-asset-icon" aria-hidden="true">
              ▧
            </span>
          )}
          <span className="rs-asset-name">{current.name}</span>
          <span className="rs-asset-size">{humanBytes(current.bytes)}</span>
          {!current.pdfSafe ? (
            <span className="rs-asset-warn">{t("assetPdfUnsafe")}</span>
          ) : null}
        </div>
      ) : props.value && !props.value.startsWith("data:") ? (
        <div className="rs-asset-missing">{t("assetMissing")}</div>
      ) : null}
    </div>
  );
}

// Props form for the block selected in the canvas. Values are kept locally while the
// selection id is unchanged (edits are echoed back by the canvas without resetting
// the form), and reset whenever the selection moves to another block. Suggestions
// are document-wide, so a same-id selection refreshes them without touching values.
//
// D017 / WP30: fields render in the fixed Content → Data → Pagination →
// Appearance → Advanced order; millimetre values display in the editor unit;
// every field carries a help tooltip.
function App() {
  const [state, setState] = useState<SelectionState>(EMPTY);
  const idRef = useRef<string | null>(null);
  const firstFieldRef = useRef<HTMLInputElement | null>(null);
  const rootRef = useRef<HTMLDivElement | null>(null);

  useEffect(() => {
    const onMessage = (event: MessageEvent) => {
      const msg = event.data as SelectionMsg | FocusMsg;
      if (msg.type === "focus") {
        // Enter-in-canvas (WP24): focus the first editable control, regardless
        // of whether this selection was freshly inserted.
        rootRef.current?.querySelector<HTMLElement>("input, select, textarea")?.focus();
        return;
      }
      if (msg.type !== "selection") {
        return;
      }
      if (msg.locale) {
        setPropsLocale(msg.locale);
        document.documentElement.lang = msg.locale;
      }
      const id = msg.id ?? null;
      const editorUnit = isEditorUnit(msg.editorUnit) ? msg.editorUnit : undefined;
      const locale = msg.locale ? resolveLocale(msg.locale) : undefined;
      if (id === idRef.current && id !== null) {
        // Same block: keep the user's in-progress edits, but refresh the
        // autocomplete suggestions (they depend on the whole document, not on
        // this block, so they can change while the selection stays put) and
        // the editor unit (a settings change re-pushes the selection).
        setState((prev) => ({
          ...prev,
          fieldPaths: msg.fieldPaths ?? prev.fieldPaths,
          collectionPaths: msg.collectionPaths ?? prev.collectionPaths,
          modelFields: msg.modelFields ?? prev.modelFields,
          modelCollections: msg.modelCollections ?? prev.modelCollections,
          editorUnit: editorUnit ?? prev.editorUnit,
          locale: locale ?? prev.locale,
          assets: msg.assets ?? prev.assets,
        }));
        return;
      }
      idRef.current = id;
      setState({
        id,
        componentType: msg.componentType ?? null,
        fields: msg.fields ?? {},
        values: msg.values ?? {},
        focusFirst: msg.focusFirst ?? false,
        fieldPaths: msg.fieldPaths ?? [],
        collectionPaths: msg.collectionPaths ?? [],
        modelFields: msg.modelFields ?? [],
        modelCollections: msg.modelCollections ?? [],
        editorUnit: editorUnit ?? "mm",
        locale: locale ?? resolveLocale(navigator.language),
        assets: msg.assets ?? [],
      });
    };
    window.addEventListener("message", onMessage);
    vscode.postMessage({ type: "ready" });
    return () => window.removeEventListener("message", onMessage);
  }, []);

  // After-insert affordance: focus the first field of a freshly inserted block.
  useEffect(() => {
    if (state.focusFirst && state.id) {
      firstFieldRef.current?.focus();
    }
  }, [state.id, state.focusFirst]);

  const setProp = (
    name: string,
    value: string | number | boolean,
    extra?: Record<string, unknown>
  ) => {
    if (!state.id) {
      return;
    }
    setState((prev) => ({
      ...prev,
      values: { ...prev.values, [name]: value, ...extra },
    }));
    // v2 inline pairs: the host creates `node.repeat`/`node.condition` only
    // when the whole pair is non-empty. The generic panel edits one field at a
    // time, so send the sibling draft values too (they are already in the
    // form state) — otherwise typing collectionPath then alias could never
    // produce a valid repeat.
    const props: Record<string, unknown> = { [name]: value, ...extra };
    if (name === "collectionPath" || name === "alias") {
      props.collectionPath =
        name === "collectionPath" ? value : state.values.collectionPath ?? "";
      props.alias =
        extra?.alias ??
        (name === "alias" ? value : state.values.alias ?? "");
    }
    if (
      state.componentType === "Conditional" &&
      (name === "fieldPath" || name === "operator" || name === "value")
    ) {
      props.fieldPath = name === "fieldPath" ? value : state.values.fieldPath ?? "";
      props.operator = name === "operator" ? value : state.values.operator ?? "truthy";
      props.value = name === "value" ? value : state.values.value ?? "";
    }
    vscode.postMessage({ type: "applyProps", id: state.id, props });
  };

  if (!state.id) {
    return <div className="rs-props-empty">{t("empty")}</div>;
  }

  const groups = groupProps(state.fields, (section) =>
    propsSectionLabel(section, state.locale)
  );
  const firstFieldName = groups[0]?.fields[0]?.[0];
  const fieldInput = (name: string, field: BlockFieldDef, autoFocus: boolean) => {
    const raw = state.values[name];
    if (field.type === "asset") {
      return (
        <AssetField
          id={state.id ?? ""}
          value={String(raw ?? "")}
          choices={state.assets}
          inputRef={autoFocus ? firstFieldRef : undefined}
          autoFocus={autoFocus}
          onChange={(value) => setProp(name, value)}
        />
      );
    }
    if (field.type === "select") {
      return (
        <select
          value={String(raw ?? "")}
          onChange={(e) => setProp(name, e.target.value)}
          autoFocus={autoFocus}
        >
          {(field.options ?? []).map((opt) => (
            <option key={opt.value} value={opt.value}>
              {opt.label}
            </option>
          ))}
        </select>
      );
    }
    if (field.type === "boolean") {
      return (
        <span className="rs-props-boolean">
          <input
            ref={autoFocus ? firstFieldRef : undefined}
            type="checkbox"
            checked={raw === true}
            onChange={(e) => setProp(name, e.target.checked)}
          />
          <span>{raw === true ? t("on") : t("off")}</span>
        </span>
      );
    }
    if (field.type === "number") {
      // Millimetres in the IR, the editor unit in the input (WP30). The value
      // is converted back at the contract precision on every edit.
      const millimetres = field.unit === "mm";
      const unit = millimetres ? state.editorUnit : field.unit;
      const display =
        typeof raw === "number"
          ? millimetres
            ? mmToUnit(raw, state.editorUnit)
            : raw
          : "";
      const min = typeof field.min === "number" && millimetres
        ? mmToUnit(field.min, state.editorUnit)
        : field.min;
      const max = typeof field.max === "number" && millimetres
        ? mmToUnit(field.max, state.editorUnit)
        : field.max;
      const step = millimetres ? unitStep(field.step, state.editorUnit) : field.step;
      return (
        <span className="rs-props-number">
          <input
            ref={autoFocus ? firstFieldRef : undefined}
            type="number"
            min={min}
            max={max}
            step={step}
            value={display}
            onChange={(e) => {
              if (e.target.value === "") {
                setProp(name, "");
                return;
              }
              const next = Number(e.target.value);
              if (!Number.isFinite(next)) {
                return;
              }
              setProp(name, millimetres ? unitToMm(next, state.editorUnit) : next);
            }}
          />
          {unit ? <span className="rs-props-unit">{unit}</span> : null}
        </span>
      );
    }
    const listKey = SUGGESTION_LISTS[name];
    const rich =
      name === "fieldPath"
        ? state.modelFields
        : name === "collectionPath"
          ? state.modelCollections
          : [];
    if (rich.length > 0) {
      return (
        <PathCombobox
          id={`rs-props-combo-${name}`}
          value={String(raw ?? "")}
          options={rich}
          inputRef={autoFocus ? firstFieldRef : undefined}
          autoFocus={autoFocus}
          onChange={(value) => setProp(name, value)}
          onSelect={(option) =>
            setProp(
              name,
              option.path,
              name === "collectionPath" &&
                String(state.values.alias ?? "").trim() === ""
                ? { alias: defaultAlias(option.path) }
                : undefined
            )
          }
        />
      );
    }
    const suggestions = listKey ? state[listKey] : [];
    const listId = suggestions.length > 0 ? `rs-props-datalist-${name}` : undefined;
    return (
      <>
        <input
          ref={autoFocus ? firstFieldRef : undefined}
          type="text"
          list={listId}
          value={String(raw ?? "")}
          onChange={(e) => setProp(name, e.target.value)}
        />
        {listId ? (
          <datalist id={listId}>
            {suggestions.map((p, i) => (
              <option key={`${p}-${i}`} value={p} />
            ))}
          </datalist>
        ) : null}
      </>
    );
  };

  const label = typeof state.values.label === "string" ? state.values.label.trim() : "";
  return (
    <div className="rs-props" ref={rootRef}>
      <div className="rs-props-header">
        <div className="rs-props-type">{state.componentType ?? t("fallbackType")}</div>
        {label ? <div className="rs-props-name">{label}</div> : null}
        <div className="rs-props-id">{state.id}</div>
      </div>
      {state.values.totalId !== undefined ? (
        <div className="rs-props-note">{t("totalDisplay", { id: String(state.values.totalId) })}</div>
      ) : null}
      {groups.length === 0 ? (
        <div className="rs-props-note">{t("noProps")}</div>
      ) : (
        groups.map((group) => (
          <section className="rs-props-section" key={group.id}>
            <h3 className="rs-props-section-title">{group.label}</h3>
            {group.fields.map(([name, field]) => (
              <label className="rs-props-field" key={name}>
                <span className="rs-props-label">
                  {field.label ?? name}
                  {field.help ? (
                    <span
                      className="rs-props-help"
                      title={field.help}
                      aria-label={field.help}
                      role="img"
                    >
                      ?
                    </span>
                  ) : null}
                </span>
                {fieldInput(name, field, state.focusFirst && name === firstFieldName)}
              </label>
            ))}
          </section>
        ))
      )}
    </div>
  );
}

const rootEl = document.getElementById("root");
if (rootEl) {
  createRoot(rootEl).render(<App />);
}
