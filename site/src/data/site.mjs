// Site identity and the single place where the public URL and base path live.
// Build-time environment overrides (used by CI and the local base-path check):
//   SITE_URL   origin only, e.g. https://fatterdev.github.io
//   BASE_PATH  /rpt-studio (project Pages) or / (custom domain)
const rawSiteUrl = process.env.SITE_URL ?? "https://fatterdev.github.io";
const rawBasePath = process.env.BASE_PATH ?? "/rpt-studio";

export const siteUrl = rawSiteUrl.replace(/\/+$/, "");

export const basePath =
  rawBasePath === "/" ? "/" : `/${rawBasePath.replace(/^\/+|\/+$/g, "")}`;

export const site = {
  name: "rpt-studio",
  title: "rpt-studio",
  description:
    "Open-source visual report designer for VS Code and Cursor: a paginated WYSIWYG canvas, an engine-neutral .rpts format, legacy report import, template export and a client-side HTML/PDF runtime.",
  url: siteUrl,
  base: basePath,
  repo: "https://github.com/fatterdev/rpt-studio",
  issues: "https://github.com/fatterdev/rpt-studio/issues",
  releases: "https://github.com/fatterdev/rpt-studio/releases",
  license: "Apache-2.0",
  licenseUrl: "https://github.com/fatterdev/rpt-studio/blob/main/LICENSE",
  noticeUrl: "https://github.com/fatterdev/rpt-studio/blob/main/NOTICE",
};

export const social = [
  { icon: "github", label: "GitHub", href: site.repo },
];

/** Prefix a root-relative path with the configured base path. */
export function withBase(path = "/") {
  const normalized = path.startsWith("/") ? path : `/${path}`;
  return basePath === "/" ? normalized : `${basePath}${normalized}`;
}
