// Inline text editing (D017 / WP26a): double-click a plain Text block on the
// canvas and type directly on the page. Presentation only — the contenteditable
// DOM is never the source of truth: blur posts ONE `setProps` text op (one undo
// step) and the canvas re-chunks from the host IR. Escape restores the rendered
// text and posts nothing. Rich runs stay in the Props panel: inline editing
// never rewrites `runs`.
//
// The selection badge (`.rs-block-badge`) lives inside the selected element;
// CSS hides it while editing and `innerText` never reads it (a display:none
// child is excluded), so the badge can never leak into the committed text.
import { CanvasOp, findNode } from "../../../src/canvasOps";
import { ProjectIR } from "../../../src/ir";

export interface InlineTextHost {
  /** The live IR (the host is the single mutator; the canvas reads it). */
  ir(): ProjectIR | undefined;
  /** One committed edit — the host applies it as a single undo step. */
  edit(op: CanvasOp): void;
  /** Editing started: transient affordances (insertion bar) must go away. */
  onStart?(): void;
}

const TEXT_SELECTOR = '[data-rs-kind="text"]';
const BADGE_SELECTOR = ".rs-block-badge";
const EDITING_CLASS = "rs-editing";

/** The edited text: line endings normalized, one trailing newline dropped
 * (browsers append one for a trailing line break / block boundary). */
function normalizeInlineText(raw: string): string {
  let text = raw.replace(/\r\n?/g, "\n");
  if (text.endsWith("\n")) {
    text = text.slice(0, -1);
  }
  return text;
}

export class CanvasInlineText {
  private element: HTMLElement | undefined;
  private original = "";
  private originalSpellcheck: string | null = null;

  constructor(
    private readonly sheets: HTMLElement,
    private readonly host: InlineTextHost
  ) {
    this.sheets.addEventListener("dblclick", this.onDoubleClick);
  }

  /** Drop the listener and leave any active edit without posting (unmount). */
  public dispose(): void {
    this.exit(true);
    this.sheets.removeEventListener("dblclick", this.onDoubleClick);
  }

  private readonly onDoubleClick = (event: MouseEvent): void => {
    const target = event.target as HTMLElement | null;
    if (!target || typeof target.closest !== "function") {
      return;
    }
    if (target.closest(BADGE_SELECTOR)) {
      return; // the selection badge is chrome, not text
    }
    const element = target.closest(TEXT_SELECTOR) as HTMLElement | null;
    if (!element || !this.sheets.contains(element)) {
      return;
    }
    // The wrapper itself must be the target: a rich-run <span> is content the
    // Props panel owns (inline editing never rewrites runs).
    if (target !== element) {
      return;
    }
    if (this.element === element) {
      return; // already editing — keep the native word selection
    }
    const id = element.getAttribute("data-rs-id");
    const ir = this.host.ir();
    if (!id || !ir) {
      return;
    }
    const node = findNode(ir, id);
    if (!node || node.kind !== "text" || node.runs !== undefined) {
      return; // fields, containers and rich runs are not inline-editable
    }
    event.preventDefault(); // no native word selection under the editor
    this.begin(element, typeof node.text === "string" ? node.text : "");
  };

  private begin(element: HTMLElement, original: string): void {
    this.exit(true); // a second double-click elsewhere cancels the first edit
    this.element = element;
    this.original = original;
    this.originalSpellcheck = element.getAttribute("spellcheck");
    element.setAttribute("contenteditable", "true");
    element.setAttribute("spellcheck", "false");
    element.classList.add(EDITING_CLASS);
    element.addEventListener("keydown", this.onKeyDown);
    element.addEventListener("blur", this.onBlur);
    // Text selection inside the editor must win over the positioned drag: the
    // press is presentation, never the start of a frame move.
    element.addEventListener("pointerdown", this.onPointerDown);
    element.focus();
    this.selectText(element);
    this.host.onStart?.();
  }

  private readonly onPointerDown = (event: PointerEvent): void => {
    event.stopPropagation();
  };

  private readonly onKeyDown = (event: KeyboardEvent): void => {
    if (event.key === "Escape") {
      event.preventDefault();
      event.stopPropagation(); // the canvas must not deselect the block
      this.exit(true);
      return;
    }
    if (event.key === "Enter") {
      // Report text is multi-line: Enter is a line break, never a commit.
      event.preventDefault();
      this.insertLineBreak();
      return;
    }
    if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === "z") {
      // Native text undo/redo wins over the canvas history while editing.
      event.stopPropagation();
    }
  };

  private readonly onBlur = (): void => {
    const element = this.element;
    if (!element) {
      return;
    }
    // A re-chunk replaced the sheet under the editor: drop the state, never
    // post a stale edit against an IR that already moved on.
    if (!element.isConnected) {
      this.exit(false);
      return;
    }
    const id = element.getAttribute("data-rs-id");
    const text = normalizeInlineText(element.innerText); // badge hidden by CSS
    const original = this.original;
    this.exit(false);
    if (id && text !== original) {
      this.host.edit({ op: "setProps", id, values: { text } });
    }
  };

  /** Leave editing: restore the original rendering (Escape/cancel) or keep the
   * typed DOM (commit — the host IR re-chunk replaces it). Never posts. */
  private exit(restore: boolean): void {
    const element = this.element;
    if (!element) {
      return;
    }
    const original = this.original;
    this.element = undefined;
    this.original = "";
    element.removeEventListener("keydown", this.onKeyDown);
    element.removeEventListener("blur", this.onBlur);
    element.removeEventListener("pointerdown", this.onPointerDown);
    element.removeAttribute("contenteditable");
    element.classList.remove(EDITING_CLASS);
    if (this.originalSpellcheck === null) {
      element.removeAttribute("spellcheck");
    } else {
      element.setAttribute("spellcheck", this.originalSpellcheck);
    }
    this.originalSpellcheck = null;
    if (restore) {
      this.renderPlainText(element, original);
    }
  }

  /** Select the text content, never the badge (it must survive the edit). */
  private selectText(element: HTMLElement): void {
    const selection = window.getSelection();
    if (!selection) {
      return;
    }
    const range = document.createRange();
    const badge = element.querySelector(`:scope > ${BADGE_SELECTOR}`);
    range.setStart(element, 0);
    if (badge) {
      range.setEndBefore(badge);
    } else {
      range.setEnd(element, element.childNodes.length);
    }
    selection.removeAllRanges();
    selection.addRange(range);
  }

  /** Enter inserts a real line break at the caret; the commit happens on blur. */
  private insertLineBreak(): void {
    const selection = window.getSelection();
    if (!selection || selection.rangeCount === 0) {
      return;
    }
    const range = selection.getRangeAt(0);
    if (!this.element || !this.element.contains(range.commonAncestorContainer)) {
      return;
    }
    // The browser's own command keeps its editing state consistent; a manual
    // Range insert makes Chrome type before the inserted <br>.
    if (document.execCommand("insertLineBreak")) {
      return;
    }
    range.deleteContents();
    const br = document.createElement("br");
    range.insertNode(br);
    range.setStartAfter(br);
    range.collapse(true);
    selection.removeAllRanges();
    selection.addRange(range);
  }

  /** Rebuild exactly what the renderer produced for a plain text node (the
   * literal text), keeping the selection badge that lives inside the element. */
  private renderPlainText(element: HTMLElement, text: string): void {
    const badge = element.querySelector(`:scope > ${BADGE_SELECTOR}`);
    element.textContent = "";
    if (text) {
      element.appendChild(document.createTextNode(text));
    }
    if (badge) {
      element.appendChild(badge);
    }
  }
}
