# ADR 0008 Ask on the hosted site

Status: accepted by the owner-delegated judge and JEV review, as in [ADR 0007](0007-hosted-edition.md). It narrows four limits of ADR 0007 for the hosted site only, each named under [What it narrows](#what-it-narrows). It decides nothing else in ADR 0007, [ADR 0001](0001-foundation.md) or [ADR 0004](0004-company-boundary.md), and it changes no crate.

## Trigger

An owner need that ADR 0007 did not foresee. The hosted site has an Ask box, and on the hosted copy it can only run a search, because every page carries `connect-src 'none'`. The owner wants a question typed there answered from the library by the owner's own model, with citations a reader can follow.

## Context

The designed path to answers is the in-product assistant: the model gate, the adapter, cite-check, the assistant page and the loopback Bridge ([AD-15](0001-foundation.md#ad-15-ui-technology-and-design-system)). None of it is built, and it serves a page only on the loopback address, so it would not reach the hosted site when it is.

The parts outside the program exist and are the owner's. The hosted site is a static-assets Worker behind Cloudflare Access (ADR 0007). The owner runs a model on the home side. A small answer service on the home side, outside this repository, already turns a question into an answer written from the best matching article and the claims it cites, with each sentence tied to a record of the library.

This record decides how a hosted page may ask that service, what may travel, what proves the reader gate did not weaken, and how it is undone.

## Decision

The hosted site gains a **hosted Ask layer**: one Worker script and two static files, all under `deploy/`. The layer is an interim. It is removed when the in-product assistant reaches the hosted site under its own record.

- **The program is unchanged.** No crate gains a listener, a network call or a page script. `fieldbook build` writes the same files. A page opened from disk or a zip is the page of ADR 0007: `connect-src 'none'`, nothing sent. The deterministic verbs stay model-free.
- **One script, two jobs.** The Worker script answers `POST /api/ask` on the site's own host, and it adds the Ask panel to each HTML page it serves. Every other response is the built file, unchanged.
- **What is added to a page.** Before `</head>`: one stylesheet link and one deferred script, both same-origin files under `/_ask/`. In the page's content security policy, in the meta tag and in the response header: `connect-src 'none'` becomes `connect-src 'self'`. Nothing else in a page changes. No inline script, no `style=""`, no other origin.
- **Off means ADR 0007.** The layer is on only when the Worker holds the three secrets named below. Without them the script passes every request to the static files untouched, so each file carries the committed headers as before, and answers `POST /api/ask` with 404 under the same headers. The site is then exactly the site of ADR 0007.
- **The answer service.** It runs on the home side, is the owner's, and is not part of this repository or of the program. It reads a checkout of the public Corpus at `main`, picks passages, calls the owner's local model and returns the answer, the records it may cite and their page addresses. It holds public content only. It keeps no log of questions or answers.
- **The request.** A JSON body with the question (at most 2,000 characters) and at most the last six turns of the thread. The Worker refuses a body over 200 KB, a method other than `POST`, and a request whose `Origin` is not the site's own. It adds nothing of the reader's identity to what it forwards.
- **The reply.** The answer text, the list of records it may cite with their addresses, and the model's name. The panel shows a citation only when its record is in that list, and links it to the library page. It shows no chip that calls an answer checked or verified.
- **The hop.** The Worker reaches the answer service over the provider's tunnel, on a hostname of its own. That hostname has its own Access application, and that application's only policy is Service Auth for one service token. The upstream address and the token's two parts are Worker secrets (`ASK_UPSTREAM`, `ASK_CLIENT_ID`, `ASK_CLIENT_SECRET`). The owner's setup token sets them; they are never in the repository, in CI or in the `hosted` environment.
- **The reader gate does not move.** `POST /api/ask` is a path of the custom domain, so the reader application of ADR 0007 covers it as it covers every page. The service token admits the Worker to the answer service and nothing else: it is in no policy of the reader application or the blocking application.
- **Readers.** Ask is for the reader group as it stands: the owner alone. A reader other than the owner could drive the owner's model, so widening the group while the layer is on needs a new review of this record first. The widening itself stays the owner's decision (ADR 0007, Readers).
- **Public library only.** A question typed into the panel leaves the browser for the provider's edge and the owner's model. Company, customer, personal and controlled information never goes into it. The panel says so in one line under its box, and the rules the answer service gives the model tell it to refuse a question that carries such a record. Company records go to a model only after the company approves that endpoint ([ADR 0004](0004-company-boundary.md)); this endpoint is not one.
- **Home side off.** When the answer service or the model does not answer, the Worker returns 503 and the panel says Ask is unavailable. Pages and search keep working: they need nothing from the home side.

## What it narrows

For the hosted site, and only while the layer is on:

| ADR 0007 says | Now |
|---|---|
| The Worker has no script, only assets | It has one script, `deploy/worker/ask.js`, with the two jobs above |
| The workflow adds, rewrites or injects nothing in a page; a built page is byte-identical on the hosted copy | The Worker adds the two elements and changes the one directive named above. Every other byte of the page is as built, and the built files themselves are uploaded unchanged. A changed page is sent without the stored file's `ETag` and length, and the Worker ignores a browser's stored tag for a page, so no copy made while the layer was off is reused |
| The pages carry `connect-src 'none'`, so a hosted page sends nothing; text pasted into a hosted page stays in that browser tab | A hosted page may call its own origin. Text typed into the Ask panel goes to the Worker and the owner's answer service. Text typed anywhere else on a page stays in the tab |
| Never: no service token | No service token in any policy of the reader application or the blocking application. One service token, for the Worker's call to the answer service alone |

"The Assistant page: on the hosted copy it is Handoff only" stands. The layer is not the Assistant page and not the Bridge. The Zone rule control of ADR 0007 stands: every provider feature that rewrites or injects into HTML stays off, and the Worker script is the one thing that adds to a page.

## Controls and evidence

The card that builds the layer has Review `owner`. It adds these rows to [docs/controls.md](../controls.md) and shows each negative control failing. Until it merges and the secrets are set, the site is the site of ADR 0007.

| Control | What it checks | Evidence | Negative control |
|---|---|---|---|
| Script scope | `deploy/wrangler.jsonc` names exactly one `main`, `worker/ask.js`, and still sets `workers_dev` and `preview_urls` to false with no `routes`, `route` or `account_id` key | A test reads the file | A second script, another `main` path or an enabled `workers_dev` fails the test |
| Same origin only | The Worker script holds no absolute URL, host name or address; its only outbound call reads its target from the secret `ASK_UPSTREAM`; the policy it writes on a page differs from `CSP_STATIC` in `connect-src 'self'` alone, and a response it makes itself carries the static policy | A test reads the script and compares the two policies | A literal `https://` in the script, a wildcard or a second origin in the policy, or any other changed directive fails the test |
| Off is static | With a secret missing, the script forwards every request to the assets and answers `POST /api/ask` with 404 | A test pins the guard in the script; the owner reads a served page against the built file once with the secrets unset | Removing the guard fails the test |
| Gate on Ask | Without a session, `POST /api/ask` on the custom host gets a 302 to the Access login host, a 401 or a 403, and never an answer | The gate probe of ADR 0007 gains this request, before and after an upload | A synthetic 200 fails the probe |
| Token isolation | The service token is in no policy of the reader or blocking application, and the answer service's Access application has one policy, Service Auth for that token | The owner reads both applications when the token is made or rotated; a request to the custom host with only the service token's headers gets the login | — (an owner check, not a test) |
| No identifiers | The checks of ADR 0007 cover `deploy/worker/` and `deploy/ask/` | The same shape check and the same search for the secrets' values | A host name planted in the script fails the check |
| Panel line | The Ask panel's script holds the public-library line, and no string that calls an answer checked, verified or approved | A test reads `deploy/ask/ask.js` | Removing the line fails the test |
| Home side off | With the answer service stopped, a page and the search page load, and Ask reports unavailable | The owner tries it once after the first deploy and after a change to the script | — (an owner check, not a test) |

## Owed by the owner

The layer goes on only after the owner has seen this list and said so.

Files that no agent edits:

- `docs/intake/data-handling.md`: section 2 gains the answer service as a place public data rests, and section 3 the fact that a question typed into the hosted Ask panel leaves the browser for the owner's model. Any line that says text typed into a hosted page stays in the tab is narrowed to match.
- `SECURITY.md`, if its scope statement is affected.

Account setup, made with the setup token, which stays in the owner's vault (ADR 0007, The setup token), and only on the owner's word:

- The service token, the answer service's Access application with its one Service Auth policy, and its tunnel route.
- The three Worker secrets. Setting them turns the layer on; deleting them turns it off.

## Consequences

**What this gives.** A question typed on the hosted site is answered from the library by the owner's model in a few seconds, with each citation linked to its record. One address serves reading, search and Ask. The site stays up when the home side is down.

**What it costs.** One Worker script, two static files, three secrets, one service token, one more Access application and a service on the home side that the owner runs. Hosted pages are no longer byte-identical to the built files while the layer is on. Every page request now runs the script.

**Risks.**

| Risk | What follows | Mitigation |
|---|---|---|
| Company information typed into Ask | It reaches the provider's edge and the owner's model, an endpoint the company has not approved | The panel's line; the model's rules refuse such a question; nothing is logged or stored; ADR 0007 already limits reading to personal devices |
| The script changes more of a page than this record allows | Hosted pages drift from the built files | The Same origin only and Off is static controls; the owner compares a served page with the built file after a change to the script |
| Service token leaked | Someone can ask the answer service questions about public content and use the owner's model | The token opens the answer service alone, not the site; the owner deletes it in the provider's dashboard and sets a new one |
| The answer service reached without the Worker | The same as a leaked token | Its hostname has its own Access application with the one Service Auth policy, and the tunnel connector checks the login again |
| A wrong answer read as the library's | A reader trusts a sentence the library does not hold | Every sentence carries its record, linked; a citation the reply does not list is dropped; an off-topic question gets "Not established in the library" |
| Script fault | Pages fail to load | Roll the Worker back to the previous version (ADR 0007, Rollback); with the secrets deleted the script only forwards |

**Rollback.** Delete the three secrets: the site is at once the site of ADR 0007. To remove the layer, revert the card's commit and redeploy from `main`, then delete the service token, the answer service's Access application and its tunnel route.

## Alternatives considered

| Option | Why not |
|---|---|
| A hosted build profile: the program emits the panel and `connect-src 'self'` for the hosted copy | It forks the hosted build from the edition build and puts a page script that calls the network into the program ahead of the model gate, cite-check and journal that the design requires |
| Real Ask only at a separate signed-in address served from the home side | It works today, but the whole site at that address is down whenever the home side is, and the hosted site's Ask box still only searches |
| Build the in-product assistant first, then a hosted adapter | It is the designed end state and it replaces this layer, but it is the longest path and the Bridge serves only the loopback address |
| The browser calls the answer service directly | It needs a second origin in the pages' policy and a host name in a repository file, which the hard stops forbid, and a second sign-in for the reader |
| A provider-hosted model | The owner chose the local model |
