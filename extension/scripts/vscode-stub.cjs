// Minimal `vscode` stub for the DesignerDocument unit test. Only the runtime
// surface the document model touches is provided; types are erased by esbuild.
class EventEmitter {
  constructor() {
    this.listeners = new Set();
    this.event = (listener) => {
      this.listeners.add(listener);
      return { dispose: () => this.listeners.delete(listener) };
    };
  }
  fire(value) {
    for (const listener of [...this.listeners]) {
      listener(value);
    }
  }
  dispose() {
    this.listeners.clear();
  }
}

module.exports = { EventEmitter };
