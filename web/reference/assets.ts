import { createHash } from "node:crypto";
import { readFileSync } from "node:fs";
import { join } from "node:path";

import { directory } from "./catalogue";

// The static help pages use the same design tokens as the application without
// loading the vault bundle. The hash covers the concatenated bytes as served.
function asset(extension: string, files: string[]) {
  const source = files.map((file) => readFileSync(join(directory, file), "utf8")).join("\n");
  const hash = createHash("sha256").update(source).digest("hex").slice(0, 16);
  return {
    fileName: `assets/help-${hash}.${extension}`,
    integrity: "sha384-" + createHash("sha384").update(source).digest("base64"),
    source,
  };
}

export const stylesheet = asset("css", [
  "../src/styles/tokens/colors.css",
  "../src/styles/tokens/typography.css",
  "../src/styles/tokens/spacing.css",
  "help.css",
]);
export const searchScript = asset("js", ["search.js"]);
