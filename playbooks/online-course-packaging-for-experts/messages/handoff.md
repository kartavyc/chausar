---
id: handoff
title: Private course package review
channel: document
audience: client
purpose: Identify the exact locally prepared files and the expert's acceptance criteria.
subject: "{{ fields.package_name }} • revision {{ fields.edition }} for private review"
approval: always
variables: [fields, params]
---
# {{ fields.package_name }} | Revision {{ fields.edition }}

Please use the private route we agreed for this review. Open the exact two files listed below. The learner guide contains the lessons and activities. Keep the instructor pack with your teaching team because it contains the answers and review evidence.

- Learner guide — `{{ fields.candidate.learner_path }}`
  SHA-256 `{{ fields.candidate.learner_sha }}`
- Instructor pack — `{{ fields.candidate.instructor_path }}`
  SHA-256 `{{ fields.candidate.instructor_sha }}`

Coverage recorded in the instructor ledger
- Lessons: {{ fields.lesson_count }}
- Outcomes with scored tasks: {{ fields.outcome_count }}
- Included source segments: {{ fields.source_count }}
- Excluded source segments: {{ fields.omitted_count }}

Use it to check the teaching sequence, permissions and answers against the material you provided.

Please open the learner copy in your private test space or accessible document viewer. Check the heading order and review it with a keyboard. For any clips in the index, play each one with the reviewed captions and compare its text alternative with what the clip teaches. Keep the answer key outside any learner view.

When you are ready, confirm the revision and both fingerprints in writing and identify the private transfer and test record. If something needs changing, send one list with the lesson or activity ID, the issue, and the source passage that supports the correction.

{{ params.desk_name }}
