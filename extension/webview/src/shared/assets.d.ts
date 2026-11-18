// URL of the expression engine's wasm asset (esbuild `?url` file loader).
declare module "*.wasm?url" {
  const wasmUrl: string;
  export default wasmUrl;
}