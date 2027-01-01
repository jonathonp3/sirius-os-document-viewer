# Agent support

Columba can expose its live document viewer state to agents over a local Unix
socket and through a stdio MCP server. Agents can inspect the documents that
are actually open in Columba, including converted copies and the current page,
instead of reading files behind the viewer's back.

This first release is read-oriented. It can open and navigate documents, but
it exposes no annotation, page-editing, save, or other document-mutation tools.

## Requirements

- A Columba window must be open for tool calls. The MCP server lists tools even
  when Columba is closed, but calls return an error until a window is running.
  The MCP bridge never launches Columba itself.
- The agent and Columba run as the same user.
- Opening a converted EPUB, Office, or RTF document uses Columba's normal
  cached-PDF conversion and may take as long as a normal open.

## Multiple windows and socket selection

Columba uses `gio::ApplicationFlags::NON_UNIQUE`, so each window can be its own
process. Each instance listens on its own socket:

```text
$XDG_RUNTIME_DIR/sirius-columba-<pid>.sock
```

The socket is created with mode `0600`. On startup and whenever the window
becomes active, Columba writes its process id to:

```text
$XDG_RUNTIME_DIR/sirius-columba.active
```

On shutdown it removes its instance socket and removes the active file only if
the file still names its own pid. This does not change Columba's `NON_UNIQUE`
or multi-window behavior.

The MCP bridge chooses a socket in this order:

1. `SIRIUS_AGENT_SOCKET`, if set. Set it to a custom path for both the Columba
   instance and the MCP process to target one specific window. Each instance
   needs a distinct value.
2. The pid in `sirius-columba.active`, resolved to that instance's socket.
3. Otherwise the single `sirius-columba-*.sock` in the runtime directory.
4. Otherwise it returns a clear error: no window is running, or multiple windows
   are running and the target is ambiguous.

When multiple windows are open, make the target window active so the active
file names it, or use `SIRIUS_AGENT_SOCKET`. The bridge retries socket
resolution and connection for about two seconds so a freshly started window has
time to accept calls.

## MCP server

Run Columba in MCP mode instead of opening a window:

```bash
columba --mcp
```

The process speaks newline-delimited JSON-RPC over standard input/output using
the Model Context Protocol stdio transport. Configure it as a stdio MCP server
using the Columba executable and the `--mcp` argument. For an AppImage
installation, the same command is:

```bash
/path/to/Columba-<version>.AppImage --mcp
```

The MCP server name is `columba`; tools therefore appear as
`mcp__columba__<tool>` in hosts that use that convention.

The bridge implements the classic MCP handshake: `initialize` echoes the
requested `protocolVersion`, advertises the `tools` capability, `tools/list`
returns `{ "tools": [...] }`, and `tools/call` returns MCP text content with
`isError: true` on failures. It answers the newer `server/discover` probe with
JSON-RPC error `-32601`, so clients such as DeepSeek Harness fall back to the
classic handshake. Tool definitions do not include `outputSchema`.

## Tools

All page numbers in tool arguments and results are **1-based**. Page ranges are
inclusive.

| Tool | Purpose |
| --- | --- |
| `list_documents` | List open documents with stable session ids, source paths, working converted-PDF paths, titles, active state, current page, and page count. |
| `read_document` | Read extracted text from an open document, optionally limited to a 1-based inclusive page range. The default is the whole document. |
| `read_page` | Read one 1-based page's extracted text plus page metadata and page size. |
| `search_document` | Search extracted page text case-insensitively, optionally filtered to one page or a page range, with match positions, context, and a limit. |
| `open_document` | Open a supported PDF, EPUB, DOCX, ODT, PPTX, or RTF file, or focus it if already open. Optionally navigate to a 1-based page. |
| `goto_page` | Navigate a document to a 1-based page, activating and focusing its tab first if needed. |
| `get_outline` | Return the document outline with titles, 1-based destination pages, and depth. |
| `activate_document` | Focus an open document and bring its Columba window forward. |
| `get_selection` | Return the text currently selected in the viewer UI and its 1-based page, if a selection exists. |

Tools that operate on an already-open document accept an `id` or `path` and
default to the active document. A path may be either the original source path
or the working converted-PDF path.

### Document identity and converted files

Each opened document gets a stable id for the lifetime of the running Columba
process. A document reopened by a page-organization operation such as rotation,
deletion, reordering, or merging gets a new id.

- `path` and `source_path` are the original file path. For a PDF they are the
  PDF path itself.
- `working_pdf_path` is present only when the document was converted, for
  example an EPUB or DOCX viewed through its cached PDF.
- `title` is the visible tab title. `name` is the original source filename.

`open_document` validates that the path is a regular file with a supported
extension. It focuses a document that is already open by either its source or
working path; otherwise it uses Columba's normal open and conversion paths. Its
`page` argument is validated after opening. If the page is out of range, the
tool returns an error and the newly opened document may remain open without
navigation.

### Page ranges and search

`read_document` accepts `start_page` and `end_page`; both default to the first
and last page. Out-of-range bounds and a start after the end are errors.

`search_document` searches page texts already extracted by Columba. It is
case-insensitive and reports non-overlapping matches in reading order. Use
`page` for one page or `start_page`/`end_page` for a range, not both. `limit`
defaults to 50 and is capped at 500. Each match contains:

- `page`: 1-based page number;
- `start` and `end`: 0-based **character** offsets within that page's text;
- `text`: the matched source text;
- `context`, `context_start`, and `context_end`: surrounding source text and
  its character offsets in the page text.

`total_matches` counts all matches in the selected pages, including matches
beyond the limit; `returned` and `truncated` describe the response.

`goto_page`, `open_document`, and `activate_document` update the real tab,
current-page, scroll, and page-entry state. `goto_page` validates the page
before it activates another tab. `get_selection` only reads the existing viewer
selection and never changes it; it returns an error when nothing is selected.

Tool results are returned as MCP text content containing JSON. Errors set
`isError` to `true` with a readable message.

## Direct control protocol

Each instance socket accepts newline-delimited JSON-RPC 2.0 with these methods:

| Method | Purpose |
| --- | --- |
| `system.hello` | Return app name, version, protocol number, and capabilities. |
| `agent.describe` | Return the server identity and the MCP tool definitions. |
| `agent.call` | Invoke a tool with `{ "name": "...", "arguments": { ... } }` and return an MCP `CallToolResult`. |

This direct protocol is intended for local tooling and tests. The MCP server is
the normal agent-facing interface.

## Safety and scope

- The socket is local to the user, is created with mode `0600`, and is not
  reachable over the network.
- Agent operations run on the GTK main thread, so tab state, page navigation,
  and UI state stay consistent.
- Read tools use Columba's already-extracted page texts, outline, and metadata.
  They do not open dialogs, render pages, or start hidden file pickers. Opening
  a document may parse or convert the file through the normal path.
- The tools do not expose annotation, form-filling, OCR, rotation, deletion,
  merging, splitting, save, or other document mutations. They also do not open
  save, print, settings, or close dialogs.
- The bridge does not launch Columba. A running window is required for tool
  calls.
