---
id: monthly-report
title: Reviewable website care report
channel: email
audience: client
purpose: Show what was observed, changed, restored and left open in one commissioned month.
subject: "{{ brief.period }} website care for {{ brief.host }}"
approval: always
variables: [brief, params]
---
Hello,

Here is the care report for **{{ brief.host }}**, covering {{ brief.from }} through {{ brief.through }} inclusive.

**Availability and coverage**

{{ brief.availability }} Source {{ brief.monitor }}. This is a sample of scheduled checks, so gaps leave site availability unknown for those times.

**Health checks**

{{#each brief.health}}- {{ item }}
{{/each}}
**Changes**

{{#each brief.changes}}- {{ item }}
{{/each}}
Verified changes {{ brief.verified }}. Restored changes {{ brief.restored }}. The change entries show the prior and proposed values, recorded result and evidence reference.

**Edit allowance**

{{ brief.used }} of {{ brief.cap }} included minutes are reserved by approved or completed content work. {{ brief.remaining }} remain in this period. Restoration time is included in the applicable reservation. Extra work needs a separate quote.

**Your next decision**

{{ brief.next }} Please reply with the ticket or observation reference if you want us to check anything in this report.

{{ params.desk_name }}
