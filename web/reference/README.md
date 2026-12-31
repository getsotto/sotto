# Sotto help centre

Vite publishes the help centre at `/help`. The library contains short answers to individual support questions. The longer developer guides live in [the guide registry](../src/seo/pages.ts).

## Update an answer

1. Find the English entry in `content/<section>.json`. Keep its slug stable so bookmarks and language links continue to work.
2. Check the example and instructions against the project. Use a disposable project and synthetic data for examples. Explain any change to stored values, membership or access before showing a command that makes that change.
3. Cite the relevant source as `path#Lfirst-Llast` at the revision pinned in [catalogue.ts](catalogue.ts). Check the line numbers against that revision. When updating the pin, recheck every citation.
4. Edit the four matching entries in `<section>.de.json`, `<section>.es.json`, `<section>.fr.json` and `<section>.pt-BR.json`. Each array holds the title, short answer, instructions and verification step. Put literal commands, options and UI labels in backticks. The build checks that each edition preserves them. The example and source are shared across editions.
5. From `web`, run `npm run typecheck`, `npm test` and `npm run build`. Run `npm run preview` to inspect the built pages and test the language links. The browser checks live in [funnel.spec.ts](../e2e/funnel.spec.ts).

## How the pages are published

[labels.ts](labels.ts) defines the section order, descriptions and links to longer guides. [The language list](../src/seo/help.ts) defines the root paths for each edition. Paths use a single segment so that the existing web server can serve clean URLs and redirect HTML aliases.

Each page has a self-referencing canonical URL and reciprocal language links. Every HTML URL goes in the sitemap once. Markdown copies have their own discovery links. Search filters the rendered directory in the browser and works without a remote search service. With JavaScript disabled, readers can still browse the same links and examples.

Only edit source files. The build generates HTML, Markdown, the stylesheet and the search script in `dist`.
