# Vesper documentation site

[vesper-lang.org](https://vesper-lang.org/) is a static site. The homepage introduces the language, the guides walk through small programs, and the reference publishes the Typst manuscript in HTML and PDF. Examples run locally in a web worker using the Stage 2 build of [@vesper/tour](../packages/vesper-tour).

## Build and check

Install Git LFS, [Aspect](https://github.com/aspect-build/aspect-cli/releases/tag/v2026.47.12), Wasmtime 51.0.1, Typst 0.15.1, and Node.js 22 or newer. The site has no npm dependencies.

From the repository root, run the following commands.

```sh
aspect ci fetch-stage2-seed
cd website
npm run build:wasm
npm run build
npm run check
```

Serve `website/dist/` with a static HTTP server. Use localhost or HTTPS for the clipboard API. Rerun `npm run build` after editing pages. Rebuild the Wasm module only when the compiler changes. To use a prebuilt module, set `VESPER_TOUR_WASM` to its path relative to `website/` or to an absolute path.

The [Aspect build](../.aspect/website.axl) recreates `dist/`, exports the HTML specification from [web.typ](../docs/manuscript/web.typ), and copies the published PDF, example downloads, and browser assets. The [Pages workflow](../.github/workflows/website.yml) typesets the PDF before it deploys. It verifies the manuscript in a separate job that the deployment does not wait for, so a failed verification marks the run red with the site already published.

## Write a page

- Edit [index.html](index.html) for the introduction, shared layout, and sidebar order. Each sidebar link corresponds to an HTML fragment under [pages](pages/) except the introduction. Examples and Playground use the same layout and appear in the top navigation.
- Start a guide with one `h1` and a `p` with class `lead`. Give each `h2` a unique, stable `id` for the page outline and search results. Write links relative to the published page without a leading slash.
- Wrap listings in `<pre><code>…</code></pre>`. Add `data-file="name.ves"` to the `pre` for a named Vesper listing. A listing named `name.vsys` that holds a `sys module` file is highlighted as `.vsys` v2. Add `data-output="42"` for a runnable example whose expected value is 42. Escape HTML characters in the code.
- Run `vesper fmt` on Vesper examples before embedding them. Keep the final newline before `</code>` so the editor opens and resets to the formatted source. The website tests compare every named Vesper listing and download with the browser formatter.
- Add moves to [redirects.txt](redirects.txt) with the old path and destination separated by a space. Keep fragments on the destination where appropriate.

## Maintain the chapter pages

Chapters 1–12 have individual pages and a [reading guide](pages/specification.html). Readers can expand each numbered subsection to see its rules, tables and code from the same web edition as `docs/reference.html`. Search favors definitions and guides. A match found only in the specification opens the relevant subsection.

Give each subsection the space a reader needs to understand the idea. In [Chapter 6](pages/docs/chapter-06.html), a slice of a buffer is enough to explain the syntax in 6.2. Following the ticket in 6.3 takes more work. Show how a normal read ends, what changes on an early exit and why the checker rejects a mismatched ticket. When the order of events matters, a timeline like the one in 6.5 can help. Link the step that needs justification to the exact rule or proof.

End each numbered subsection with a short prompt in `<p class="exercise">` and one standalone `<pre data-file="name.ves" data-editable data-output="42"><code>…</code></pre>`. Give each program a unique filename and its actual output. Tell the reader what they can change. For examples that model a device or a compiler check, explain which part the program simulates. The build includes the same prompt and program under “Try the example” in the full reference.

Each editor formats code after a short typing pause. Clear **Format on type** to format only when you click **Format** or press **Shift+Alt+F**. The browser remembers this choice by filename. Incomplete programs stay as you typed them.

Run and Format use [one queue](tour-client.js) per page. A [shared worker](tour-worker.js) loads and compiles the browser interpreter on the first request. Browsers without shared workers use one dedicated worker per page. The Stage 2 heap grows without a reset operation, so each request gets fresh memory from the cached module. Edits and results stay in the tab where you made them.

Describe features in the present tense. The [web edition wording](reference-wording.json) maps individual passages in the Typst export to their website wording before the build creates chapter pages and the search index. Keep the markup and inline code intact. In program listings, only matching line comments can change. Preserve proof assumptions, limits of the models and the distinction between performance budgets and measurements. The PDF retains the manuscript wording.

Start each [chapter guide](pages/docs/) with a numbered `h1` and a `p` of class `lead`. Give every numbered section an `h2` with its original label from [content.typ](../docs/manuscript/content.typ), in order. The build supplies section numbers. For example, link to `chapter-06.html#ch-fission-5` for the explanation in section 6.5. A citation to `reference.html#ch-fission-5` in a chapter opens the corresponding specification text in place. Later chapters and appendices open in the full edition.

Use `code` for identifiers. Link example names to their definitions. For recurring concepts, add a `dt` with a unique ID and a plain title to the [glossary](pages/glossary.html), followed by a `dd` explaining the term. Use `data-also` for alternative phrases or plurals and `data-code` for exact code spellings. Separate entries with `|`. The [linker](../.aspect/lib/website-links.axl) prefers longer phrases and preserves explicit links. The site also uses these names to link tokens in code examples.

Explain each named inference rule in [Reading the rules](pages/rules.html). Use the name in brackets inside `code` and give the list item an ID such as `rule-T-Let`. The build links the name to its formula and the caption back to its explanation.

The tests compare each chapter with the full edition and check glossary entries, identifier links, search targets, the sitemap, runnable examples and browser compiler regressions. The language and library specification lives in [docs/manuscript](../docs/manuscript/) and requires owner review for changes.

## Assets

Inter and JetBrains Mono are served locally. Their SIL Open Font License files are in [fonts](fonts/). The canonical project marks in [brand](brand/) are shared with the specification and compiler tests.
