---
id: handoff
title: Localization delivery record
channel: document
audience: client
purpose: Reconcile what the authorized recipient acknowledged against the approved files.
subject: "Delivery record for {{ fields.track_label }} {{ fields.revision }}"
approval: always
variables: [fields, source]
---
# Localization delivery record

- Programme: {{ source.asset }}
- Locked cut: {{ source.cut }}
- Language: {{ fields.locale }}
- Track revision: {{ fields.revision }}
- Reviewed cues: {{ fields.cue_count }}
Confirmed receipt date: {{ fields.delivered_on }}

Files

- {{ fields.file_name }} (SHA-256 {{ fields.file_sha }})
{{#if fields.output_kind == 'dub'}}- {{ fields.audio_qc.name }} (SHA-256 {{ fields.audio_qc.sha256 }})
{{/if}}
The names and fingerprints identify the reviewed versions associated with your delivery. For a question about wording or sync, please give the revision and cue number or playback time. If you plan to use the track with a different cut or on a different destination, please contact us to review that use first.
