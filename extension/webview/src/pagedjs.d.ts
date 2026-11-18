declare module "pagedjs" {
  export interface PagedPreviewFlow {
    pages: unknown[];
    performance: number;
    size: unknown;
  }

  export class Previewer {
    constructor(options?: unknown);
    preview(
      content: Node | string | { content: Node | string },
      stylesheets?: Array<Record<string, string>>,
      renderTo?: Element
    ): Promise<PagedPreviewFlow>;
  }

  // Custom handlers (pagedjs utils/handlers): classes whose constructor
  // receives (chunker, polisher, caller) and whose methods matching hook names
  // bind to the hooks — e.g. `afterRendered(pages)`.
  export function registerHandlers(...handlers: unknown[]): void;
  export const registeredHandlers: unknown[];
}