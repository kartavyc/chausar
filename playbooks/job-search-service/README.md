# Job search desk

A playbook for a small service that helps people who have a job find the next one. It runs on the Job search part of Chausar, which keeps the waiting list, profiles, jobs, papers, interviews and reports. This package adds the team, the letters, the times of day, and the business around it.

What it does, from the first form to the last letter: a sign-up becomes one candidate file. You choose whom to help. The person agrees in writing, answers five questions and confirms their profile. Jobs are read on employers' own pages and put to them in a short list. A CV and a letter are written for each job they choose, from what they confirmed and nothing else. They send every application themselves. An email to a person at an employer waits for the candidate's answer to the question showing the exact Outreach draft and for the owner's review. Interviews are put in the plan at a time they said yes to. Each week they get a report made from records. When they leave they are told what is erased, and then it is.

For approval by email, Careers needs a reply from a sender it can verify. The candidate must confirm that they control a separate address and agree to use it for these messages. Keep that address on their candidate record and in the playbook's client details. Outreach blocks approval emails to connected sending addresses, including aliases that point to the same mailbox.

For direct approval, the workspace owner can open the candidate's **Emails** in **Job search**, choose **Write to an employer**, and prepare the draft. Use **Their yes** to reopen a waiting draft, or **Get approval directly** if a draft in **Needs you** still needs a confirmed reply. Choose **Show approval question** and show the candidate the complete question in a private conversation. When they reply directly, record their exact answer with the code and review the draft before choosing **Record their yes**. This approves the reviewed email or set for sending from the candidate's mailbox. If the draft changes, show the new question and get a fresh answer.

What it leaves open, on purpose: the price, the interview promise, the deadline, the guarantee, the refund and the renewal. No letter states one of them until you decide it on the Job search screen, under Terms. Until a price is decided, the fee step stops and says so and nothing is billed.

- Every message its scenarios send, in order: `docs/verification/playbooks/job-search-service/`.
- Check it with `chausar playbook check playbooks/job-search-service`.
