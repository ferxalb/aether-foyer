# Image attachments

How an image gets from the composer to a model, and what is guaranteed on the way.

## Accepting an image

`work::image::inspect` is the only gate. It decides the format from the bytes (PNG, JPEG,
GIF, WebP; nothing else, SVG included), reads the dimensions from the header without decoding,
and refuses anything empty, over 5 MB, or outside 1–8000 px per side. A file name, a clipboard
type or an extension never decides anything; an extension only tells a paste of file paths
from a paste of text.

| Limit | Value |
| --- | --- |
| Bytes per image | 5 MB |
| Side | 1–8000 px |
| Images per message | 8 |
| Bytes per message | 20 MB |
| Images sent with a request | 8 newest, each once |

Ways in (paste, drop, picker) all end in `Tray::add`: duplicates (same SHA-256) and anything past
a limit are refused with a notice. Paths are read only if they are regular files within the
limit. The tray is cleared when the project changes and is never sent without pressing Send.

## What is recorded

`image.attached {sha256, media_type, bytes, width, height, name}` after `turn.submitted` and
before the first request. The reducer applies the same rules to a replayed log as to a live
one (valid hash and media type, limits, no duplicate, nothing after the first request). The
log never holds bytes. The image is written first (`work::blobs`: temporary file, rename,
0600 in a 0700 folder, deduplicated by hash), and only then is the event recorded, so the log
never names a file that is not on disk. Blobs are not deleted automatically: a log may still
refer to them. Deleting work history leaves them; they hold no names, only content.

## What is sent

`harness::images::Images::select` runs once when a turn starts and fixes what every request
of the turn sends (so the provider's prompt cache stays valid):

* the newest 8 distinct images of the session, read back through `Blobs::get`, which
  re-hashes; each becomes a label text block and a canonical
  `{"type":"image","source":{"type":"base64","media_type","data"}}` block before the
  instruction;
* an older image becomes a note ("only the 8 most recent images are sent");
* a missing, damaged or store-less image becomes a note naming the reason. The model is told;
  unchecked bytes are never sent.

The Anthropic adapter sends the canonical block unchanged. The OpenAI adapters turn it into
`image_url` (Chat Completions) or `input_image` (Responses) parts with a data URL; a message
without an image keeps its plain-string form. Malformed image blocks are left out.

Every image is charged 1,600 estimated tokens (`wire_len`), an upper bound, so base64 never
counts as text. The provider's reported usage stays the authority.

## What does not happen

* Sub-agents never receive images; their task text is all they get.
* A provider that has not declared `accepts_images` is never sent one. An OpenAI-compatible
  endpoint declares it, and a server without vision answers with its own error.
* A temporary session (history off) keeps images only for the turn they were attached to; on
  the next turn they are reported unavailable.
* No thumbnails, no OCR, no resizing or re-encoding: the bytes sent are the bytes attached.
