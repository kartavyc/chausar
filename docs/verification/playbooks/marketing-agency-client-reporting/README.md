# Local verification

The strict playbook check passed with 78 steps across three scenarios, zero warnings and zero blocked checks. It ran from the shared checkout using the prebuilt `target-parity-local/round-b/merged27c/bin/chausar` and throwaway Chausar and Codex homes. The scenarios supplied owner choices and a stand-in mailbox. No account was accessed and no external message, report or invoice was issued.

| Scenario | Passed steps | Evidence |
| --- | ---: | --- |
| `monthly-cycle` | 39 | The first month establishes a baseline. November shows a change of +240 sessions (+20.0%), +15 inquiries from an observed zero with the percentage withheld, and a decrease of INR 200.00 in spend. The next month resets only the changed sessions definition. Repeated runs prepare one permissioned reply and one eligible INR 3,200.00 draft invoice, after the month in which handoff was logged closes. One handoff meets its deadline and another misses it. |
| `revision-control` | 20 | A duplicate month and duplicate KPI are held. A reviewed correction replaces revision 1 without a second fee. The following month compares 858 sessions to the corrected baseline of 715 (+143, +20.0%). |
| `source-gaps` | 19 | The check distinguishes missing GA4 access, provisional spend, a disputed inquiry mirror (20 versus 16 with a tolerance of 1), and a secondary export with the wrong date range. A separate call-tracking measure is left out of the CRM count. Complete approval cannot authorize a partial draft. Edits after review and closed client authority block handoff. An inflated-data request is disqualified. |

## Rendered outputs

Seven report bodies are asserted in full in the test scenarios and checked for private account aliases, evidence references and contact details. Two are held previews. The approved reports remain in their fictional test records. The approval and handoff choices in the scenarios are test choices only.

- [First baseline](first-baseline.md)
- [November report with a valid comparison](../../../../playbooks/marketing-agency-client-reporting/samples/monthly-report.md)
- [Changed measurement baseline](changed-baseline.md)
- [Numbered correction](corrected-month.md)
- [Held preview with disputed totals](disputed-source-preview.md)
- [Held preview with a mismatched period](mismatched-range-preview.md)
- [Reviewed partial report](partial-month.md)
- [First reply captured in the stand-in mailbox](inquiry-reply.md)

The later corrected-baseline comparison is asserted in the workflow output. The scenarios also render the scope quote, source request and internal billing note. Live platform extraction, comparison of exports to account dashboards, human agency approval, PDF formatting and private delivery remain manual.
