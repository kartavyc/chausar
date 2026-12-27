# Job search desk

A playbook for a small service that helps people who have a job find the next one. It runs on the Job search part of Chausar, which keeps the waiting list, profiles, jobs, papers, interviews and reports. This package adds the team, the letters, the times of day, and the business around it.

What it does, from the first form to the last letter: a sign-up becomes one candidate file. You choose whom to help. The person agrees in writing, answers five questions and confirms their profile. Jobs are read on employers' own pages and put to them in a short list. A CV and a letter are written for each job they choose, from what they confirmed and nothing else. They send every application themselves. An email to a person at an employer waits for the candidate to approve the exact Outreach draft and for the owner to review it. Interviews are put in the plan at a time they said yes to. Each week they get a report made from records. When they leave they are told what is erased, and then it is.

Before choosing someone from the waiting list, open their **Candidate file** in Records. In a private conversation with the candidate, ask them to show they control a private address and want invitations, papers and other desk mail there. Save it as **Service email** and tick the confirmation. Use an address separate from every connected sending mailbox, including aliases that reach the same mailbox. Job search uses this address when you choose them. The address entered on the signup form stays on the waiting-list record.

After updating the playbook, verify the saved address on existing files with each candidate and tick the confirmation. To confirm an address again, first clear the confirmation and save, then tick it and save. If the confirmed address differs from the one in Job search, the owner can copy it across with `careers.candidate_contact_set` using the Job search candidate ID and the confirmed email. After an address change, close any unsent draft to the old address and prepare a fresh one for review. If the candidate has no suitable address, arrange the review privately and leave the desk email on hold.

Run **Write to somebody at an employer** from the playbook for a job the candidate chose. It prepares the email from the candidate’s own connected mailbox and saves the Outreach link so later employer replies reach the right candidate and job. When inbox sender verification is unavailable, the workflow hands the saved draft to the workspace owner in **Job search**.

Open the candidate’s **Emails** in **Job search** and find the existing draft by recipient and subject. Use **Their yes** or **Get approval directly**, then choose **Show approval question**. Show the candidate the full question privately. Review the draft and enter their exact reply with the code before choosing **Record their yes**. This approves the reviewed draft for sending from the candidate’s mailbox. If the draft changes, show the new question and get a fresh answer.

The local playbook check supplies a stand-in sender verifier and exercises the inbox path. That path sends a separate question for owner approval, binds a verified reply to that exact question, then waits for the owner to approve the employer email in Outreach. The candidate must control a separate reply address, agree to use it, and have it on both their candidate record and the playbook client file. Outreach blocks question emails to connected sending addresses and aliases of those mailboxes.

To end the service, use **End the service** in Job search or confirm the candidate's request in **Read what a candidate writes**. Both stop desk work and prepare the last letter for your approval in Outreach. After it is sent, **Erase people who have left** asks you to approve erasure for that closure. Update an installed copy of the playbook to get the desk transitions for reopening and restarting service.

If the candidate asks for their data to be erased, use the privacy erasure controls. Candidate data also expires after 183 days without activity, including when a final letter could not be sent or an erasure approval is still pending.

What it leaves open, on purpose: the price, the interview promise, the deadline, the guarantee, the refund and the renewal. No letter states one of them until you decide it on the Job search screen, under Terms. Until a price is decided, the fee step stops and says so and nothing is billed.

- Every message its scenarios send, in order: `docs/verification/playbooks/job-search-service/`.
- Check it with `chausar playbook check playbooks/job-search-service`.
