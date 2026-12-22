# Unknown-outcome retry boundary: per-operation special case or one uniform rule?

Date: 2026-12-16. Scope: light research (about 12 sources). Confidence labels: certain / likely / uncertain.

## Q1. Is DELETE idempotent, and who handles delete, re-create, delete?

Findings
- RFC 9110 section 9.2.2: "PUT, DELETE, and safe request methods are idempotent." Idempotent requests "can be repeated automatically if a communication failure occurs before the client is able to read the server's response." A client "SHOULD NOT automatically retry a non-idempotent method" unless it knows the semantics are idempotent. (certain) https://www.rfc-editor.org/rfc/rfc9110.txt (9.2.2, 9.3.5)
- RFC 9110 section 9.3.5 defines DELETE as removing the association between the target URI and its resource. It says nothing about a later re-create at the same URI; that is exactly the ABA gap. (certain)
- Stripe: "Don't send idempotency keys in GET and DELETE requests because it has no effect. These requests are idempotent by definition." Keys are only for POST. (certain) https://docs.stripe.com/api/idempotent_requests
- Google AIP-194: clients should auto-retry requests whose repeats cause no unintended state change; but DEADLINE_EXCEEDED is on the "never auto-retry" list because "an application can set a deadline, which must be honored". This is about automatic retry, not a user pressing a button again. (certain) https://google.aip.dev/194 (source: https://github.com/aip-dev/google.aip.dev/blob/master/aip/general/0194.md)
- Google AIP-135 (Delete): has a "Protected delete" section: if a resource has an etag, the delete request may carry it, and a mismatch "must fail with an ABORTED error code". Declarative-friendly resources must provide the etag on Delete. AIP-154 explains the etag as the guard against two actors "stomping over" each other. (certain) https://google.aip.dev/135 , https://google.aip.dev/154
- Kubernetes: DeleteOptions.preconditions ("Must be fulfilled before a deletion is carried out. If not possible, a 409 Conflict status will be returned"); Preconditions has optional uid and resourceVersion. uid is what distinguishes "same name, re-created object". (certain) https://kubernetes.io/docs/reference/kubernetes-api/common-definitions/delete-options/ , https://github.com/kubernetes/apimachinery/blob/master/pkg/apis/meta/v1/types.go (type Preconditions)
- GCS: ifGenerationMatch precondition on object requests, 412 on mismatch. Same pattern. (certain) https://cloud.google.com/storage/docs/request-preconditions
- AWS Builders' Library, "Late arriving requests": discusses a retried request that arrives after a second actor deleted the resource; says the right answer "can vary from service to service", and EC2 RunInstances honors the original idempotent contract (least astonishment). Frames it as an edge case to decide per service, not as a reason to forbid retry. (certain) https://aws.amazon.com/builders-library/making-retries-safe-with-idempotent-APIs/
- Microsoft REST/Azure guidelines: not examined in depth; only a one-line statement that customers can build fault-tolerant apps with "retries/idempotency/optimistic concurrency". (uncertain on details) https://github.com/microsoft/api-guidelines/blob/vNext/azure/Guidelines.md

Reading (interpretation): the industry treats delete-retry as safe by default and treats the re-create race as a protocol concern solved by a precondition token (etag / uid / generation), optional and used only where the caller needs "delete exactly this version". Nobody solves it by removing the retry affordance.

## Q2. UI guidance on timeouts, unknown outcome and retry for destructive actions

- NN/g, 10 usability heuristics, #1 and #9: show system status; help users recognize, diagnose and recover from errors. #5 Error prevention: "eliminate error-prone conditions, or check for them and present users with a confirmation option before they commit". https://www.nngroup.com/articles/ten-usability-heuristics/ (certain)
- NN/g, "Confirmation Dialogs Can Prevent User Errors - If Not Overused": confirmation is for serious errors, and overuse makes people click through automatically. Supports spending friction only where severity is high. https://www.nngroup.com/articles/confirmation-dialog/ (certain for the headline; I read the summary only)
- Not found: any NN/g, Microsoft, Apple or GNOME HIG text that says destructive actions should lose their retry button after an unknown-outcome timeout. I did not read the Microsoft/Apple/GNOME HIG pages in full; this is "not located", not "does not exist".

Reading: the guidance puts the friction before the destructive action (confirmation), not after a timeout.

## Q3. Real apps

- Syncthing GUI (source): Remove Device opens a confirm modal (Yes / No) (https://github.com/syncthing/syncthing/blob/main/gui/default/syncthing/device/removeDeviceDialogView.html). deleteDevice() removes the device from the in-memory config and calls saveConfig(), which PUTs the whole config to /rest/config and always calls refreshConfig() in finally; the modal is hidden only in the .then (https://github.com/syncthing/syncthing/blob/main/gui/default/syncthing/core/syncthingController.js). So: no per-operation unknown-outcome handling; same path as Save; the UI re-reads state. (certain for what the code shows; I did not trace the failure toast behavior)
- Tailscale admin, VS Code remove remote, GitHub Desktop remove remote: not found. I fetched the GitHub Desktop remote-management doc page and searched for timeout/retry handling but located nothing; Tailscale and VS Code sources were not searched in depth. Say "unknown".

## Q4. When to spend effort on a rare edge case

- NN/g severity rating: severity combines frequency, impact, and persistence (plus market impact). https://www.nngroup.com/articles/how-to-rate-the-severity-of-usability-problems/ (certain)
- FMEA risk priority number (severity x occurrence x detection) is the classic form. https://en.wikipedia.org/wiki/Failure_mode_and_effects_analysis (secondary source; certain it exists, did not verify scoring scales)
- YAGNI: not sourced here (general principle).
Application: occurrence is very low (stuck daemon AND an intervening re-add of the same ID inside one 10 s window); detection is good (the dialog tells the person to check the list; the list is visible); severity is low-to-moderate and recoverable (a re-added PC entry can be added again; no data loss outside this list, no security hole).

## Implication for the Remove case

- Option A ([Close] only): no source supports removing the retry button for DELETE. It is a per-operation special case that the standards do not ask for, and it costs the person extra steps in the rare case it triggers. Not supported.
- Option B ([Remove] back on like Add/Save): matches RFC 9110 (DELETE idempotent, repeat after lost response is the intended use), Stripe (DELETE idempotent by definition), and the project's "block only the minimum" rule. Residual ABA risk is low-likelihood and recoverable. Supported as the default.
- Option C (B plus ID+version precondition): this is the recognized fix (AIP-135 protected delete, Kubernetes preconditions.uid/resourceVersion, GCS ifGenerationMatch). Worth doing only if the daemon already has a per-entry revision or an instance token cheap to carry. It fixes the cause at the protocol, once, instead of in each dialog. Do not add a new version concept just for this.

Recommendation: B now; C as a follow-up if an entry revision already exists or other operations also need it. Confidence: likely.

## Boundary rule the project could adopt

1. Default: after a no-answer, every dialog keeps its fields and message and brings its main button back (rule 6). No per-operation UI branches.
2. Special-case an operation only if a repeat can cause harm that is both irreversible or security-relevant AND not preventable by a protocol-level precondition. If a precondition (id + version) can make a stale repeat refuse, put it in the request, not in a dialog exception.
3. A new exception needs a written severity argument (frequency x impact x detectability); "possible in theory" is not enough.

Cost-heaviest task this run: fetching and extracting text from about ten web pages to confirm exact quotes.
