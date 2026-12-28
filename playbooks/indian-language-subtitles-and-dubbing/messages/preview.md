---
id: preview
title: Review the named track revision
channel: document
audience: client
purpose: Invite written approval of a staged language track against the locked cut.
subject: "Preview of {{ fields.track_label }} {{ fields.revision }}"
approval: always
variables: [fields, source]
---
Please review the {{ fields.locale }} version of {{ source.asset }} against {{ source.cut }} in your agreed preview player.

- Timed text file: {{ fields.file_name }}
- Revision: {{ fields.revision }}
- Timed text fingerprint (SHA-256): {{ fields.file_sha }}
Reviewed cues: {{ fields.cue_count }}

The native reviewer checked meaning and timing against the locked cut. Their back-translation samples:

{{#each fields.back_checks}}- Cue {{ item.id }}: {{ item.meaning }}
{{/each}}
{{#if fields.output_kind == 'dub'}}For this dubbed version, the timed text is the spotting guide. Please review {{ fields.audio_qc.name }} (SHA-256 {{ fields.audio_qc.sha256 }}) against picture.{{else}}Please load the subtitle file against the locked picture and check script display, wording and cue timing.{{/if}}

To request a correction, point us to the cue number or playback time and the wording you want reviewed. When the version is ready, reply with written approval of the listed files for the agreed destination.
