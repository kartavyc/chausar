# A date passes, and only the accountant a client allowed is written to; an item named with a forbidden phrase and one not yet checked are not reminded

Scenario `accountants-and-words` (tests/3c-accountants-and-words.yaml), 14 steps passed. Every message below left a stand-in mailbox in the playbook check; nothing was sent to anyone real.

Who wrote what: every message's words come from the playbook's own templates, filled in by code from the records. No model wrote any of them. Where a model was asked (to say what a reply means, or to read names, dates and figures out of one), its answers are scripted in the scenario file, so any words of a model quoted in a message, such as a summary of a dispute, are scripted too. Every approval and every choice was made by the scenario in place of the owner; that is a test, not the owner's yes.

---

## 1. Trade permit Alder: no acknowledgement for 1 March 2027

- Story date: 2027-03-24 10:10
- To: asha@alderfoods.example
- From: con_desk
- About: rc_item Trade permit Alder
- Purpose: service
- Prepared by: step 1: the workflow reminder-run ran
- Released by: step 2: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello Asha Verma,
>
> Trade permit Alder (Municipal permits office) was due on 1 March 2027, and nothing has reached us to show it was done. We sent you no reminder about it.
>
> If it was done, reply with the acknowledgement number or the licence number and the day, and we will record it. If it was not, please ask Alder Foods accountants what happens next. We cannot tell you what follows a missed date, and we do not file for you.
>
> Regards,
> Anjali Deshpande
> Duedate Desk

---

## 2. Trade permit Birch: no acknowledgement for 1 March 2027

- Story date: 2027-03-24 10:10
- To: bhavin@birchtex.example
- From: con_desk
- About: rc_item Trade permit Birch
- Purpose: service
- Prepared by: step 1: the workflow reminder-run ran
- Released by: step 2: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello Bhavin Shah,
>
> Trade permit Birch (Municipal permits office) was due on 1 March 2027, and nothing has reached us to show it was done. We sent you no reminder about it.
>
> If it was done, reply with the acknowledgement number or the licence number and the day, and we will record it. If it was not, please ask Birch Textiles accountants what happens next. We cannot tell you what follows a missed date, and we do not file for you.
>
> Regards,
> Anjali Deshpande
> Duedate Desk

---

## 3. Alder Foods: Trade permit Alder, due 1 March 2027

- Story date: 2027-03-24 10:10
- To: books@alderca.example
- From: con_desk
- About: rc_item Trade permit Alder
- Purpose: service
- Prepared by: step 1: the workflow reminder-run ran
- Released by: step 2: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello Alder Foods accountants,
>
> Alder Foods asked us to keep their renewal and filing dates and allowed us to write to you if one passed without an acknowledgement reaching us. Trade permit Alder (Municipal permits office) was due on 1 March 2027. We had sent no reminder about it, and we have no acknowledgement on file.
>
> This may only mean that it was done and we were not told. We know nothing about whether it applies to them or what follows, and we are not asking you to act; we thought you would want to know.
>
> Regards,
> Anjali Deshpande
> Duedate Desk

---

## 4. Trade permit Cedar: no acknowledgement for 1 March 2027

- Story date: 2027-03-24 10:10
- To: chetan@cedartools.example
- From: con_desk
- About: rc_item Trade permit Cedar
- Purpose: service
- Prepared by: step 1: the workflow reminder-run ran
- Released by: step 2: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello Chetan Rao,
>
> Trade permit Cedar (Municipal permits office) was due on 1 March 2027, and nothing has reached us to show it was done. We sent you no reminder about it.
>
> If it was done, reply with the acknowledgement number or the licence number and the day, and we will record it. If it was not, please ask Cedar Tools accountants what happens next. We cannot tell you what follows a missed date, and we do not file for you.
>
> Regards,
> Anjali Deshpande
> Duedate Desk
