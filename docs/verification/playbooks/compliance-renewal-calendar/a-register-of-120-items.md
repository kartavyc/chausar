# A client with 120 items, reminders for those within thirty days and one letter that lists them all

Scenario `a-register-of-120-items` (tests/3-a-register-of-120-items.yaml), 10 steps passed. Every message below left a stand-in mailbox in the playbook check; nothing was sent to anyone real.

Who wrote what: every message's words come from the playbook's own templates, filled in by code from the records. No model wrote any of them. Where a model was asked (to say what a reply means, or to read names, dates and figures out of one), its answers are scripted in the scenario file, so any words of a model quoted in a message, such as a summary of a dispute, are scripted too. Every approval and every choice was made by the scenario in place of the owner; that is a test, not the owner's yes.

---

## 1. Harbour Foods: your dates, March 2027

- Story date: 2027-03-05 10:20
- To: zoya@harbourfoods.example
- From: con_desk
- About: rc_client Harbour Foods
- Purpose: service
- Prepared by: step 1: the workflow month-view ran
- Released by: step 2: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello Zoya Merchant,
>
> This is the register we keep for Harbour Foods as it stands on 5 March 2027. It lists every item we hold for you, grouped by what you may need to do about it.
>
> Next ninety days
>
> - 7 March 2027: Licence 001 (Harbour office 1). Get ready: nothing named yet
> - 19 March 2027: Licence 002 (Harbour office 2). Get ready: nothing named yet
> - 31 March 2027: Licence 003 (Harbour office 3). Get ready: nothing named yet
> - 14 April 2027: Licence 004 (Harbour office 4). Get ready: nothing named yet
> - 18 April 2027: Licence 005 (Harbour office 1). Get ready: nothing named yet
> - 22 April 2027: Licence 006 (Harbour office 2). Get ready: nothing named yet
> - 26 April 2027: Licence 007 (Harbour office 3). Get ready: nothing named yet
> - 30 April 2027: Licence 008 (Harbour office 4). Get ready: nothing named yet
> - 4 May 2027: Licence 009 (Harbour office 1). Get ready: nothing named yet
> - 8 May 2027: Licence 010 (Harbour office 2). Get ready: nothing named yet
> - 12 May 2027: Licence 011 (Harbour office 3). Get ready: nothing named yet
> - 16 May 2027: Licence 012 (Harbour office 4). Get ready: nothing named yet
> - 20 May 2027: Licence 013 (Harbour office 1). Get ready: nothing named yet
> - 24 May 2027: Licence 014 (Harbour office 2). Get ready: nothing named yet
> - 28 May 2027: Licence 015 (Harbour office 3). Get ready: nothing named yet
> - 1 June 2027: Licence 016 (Harbour office 4). Get ready: nothing named yet
>
> Passed with no acknowledgement
>
> Nothing.
>
> Not yet checked, so we send no reminder on them
>
> Nothing; every item has had its date read on an official page.
>
> Later
>
> - 5 June 2027: Licence 017 (Harbour office 1)
> - 9 June 2027: Licence 018 (Harbour office 2)
> - 13 June 2027: Licence 019 (Harbour office 3)
> - 17 June 2027: Licence 020 (Harbour office 4)
> - 21 June 2027: Licence 021 (Harbour office 1)
> - 25 June 2027: Licence 022 (Harbour office 2)
> - 29 June 2027: Licence 023 (Harbour office 3)
> - 3 July 2027: Licence 024 (Harbour office 4)
> - 7 July 2027: Licence 025 (Harbour office 1)
> - 11 July 2027: Licence 026 (Harbour office 2)
> - 15 July 2027: Licence 027 (Harbour office 3)
> - 19 July 2027: Licence 028 (Harbour office 4)
> - 23 July 2027: Licence 029 (Harbour office 1)
> - 27 July 2027: Licence 030 (Harbour office 2)
> - 31 July 2027: Licence 031 (Harbour office 3)
> - 4 August 2027: Licence 032 (Harbour office 4)
> - 8 August 2027: Licence 033 (Harbour office 1)
> - 12 August 2027: Licence 034 (Harbour office 2)
> - 16 August 2027: Licence 035 (Harbour office 3)
> - 20 August 2027: Licence 036 (Harbour office 4)
> - 24 August 2027: Licence 037 (Harbour office 1)
> - 28 August 2027: Licence 038 (Harbour office 2)
> - 1 September 2027: Licence 039 (Harbour office 3)
> - 5 September 2027: Licence 040 (Harbour office 4)
> - 9 September 2027: Licence 041 (Harbour office 1)
> - 13 September 2027: Licence 042 (Harbour office 2)
> - 17 September 2027: Licence 043 (Harbour office 3)
> - 21 September 2027: Licence 044 (Harbour office 4)
> - 25 September 2027: Licence 045 (Harbour office 1)
> - 29 September 2027: Licence 046 (Harbour office 2)
> - 3 October 2027: Licence 047 (Harbour office 3)
> - 7 October 2027: Licence 048 (Harbour office 4)
> - 11 October 2027: Licence 049 (Harbour office 1)
> - 15 October 2027: Licence 050 (Harbour office 2)
> - 19 October 2027: Licence 051 (Harbour office 3)
> - 23 October 2027: Licence 052 (Harbour office 4)
> - 27 October 2027: Licence 053 (Harbour office 1)
> - 31 October 2027: Licence 054 (Harbour office 2)
> - 4 November 2027: Licence 055 (Harbour office 3)
> - 8 November 2027: Licence 056 (Harbour office 4)
> - 12 November 2027: Licence 057 (Harbour office 1)
> - 16 November 2027: Licence 058 (Harbour office 2)
> - 20 November 2027: Licence 059 (Harbour office 3)
> - 24 November 2027: Licence 060 (Harbour office 4)
> - 28 November 2027: Licence 061 (Harbour office 1)
> - 2 December 2027: Licence 062 (Harbour office 2)
> - 6 December 2027: Licence 063 (Harbour office 3)
> - 10 December 2027: Licence 064 (Harbour office 4)
> - 14 December 2027: Licence 065 (Harbour office 1)
> - 18 December 2027: Licence 066 (Harbour office 2)
> - 22 December 2027: Licence 067 (Harbour office 3)
> - 26 December 2027: Licence 068 (Harbour office 4)
> - 30 December 2027: Licence 069 (Harbour office 1)
> - 3 January 2028: Licence 070 (Harbour office 2)
> - 7 January 2028: Licence 071 (Harbour office 3)
> - 11 January 2028: Licence 072 (Harbour office 4)
> - 15 January 2028: Licence 073 (Harbour office 1)
> - 19 January 2028: Licence 074 (Harbour office 2)
> - 23 January 2028: Licence 075 (Harbour office 3)
> - 27 January 2028: Licence 076 (Harbour office 4)
> - 31 January 2028: Licence 077 (Harbour office 1)
> - 4 February 2028: Licence 078 (Harbour office 2)
> - 8 February 2028: Licence 079 (Harbour office 3)
> - 12 February 2028: Licence 080 (Harbour office 4)
> - 16 February 2028: Licence 081 (Harbour office 1)
> - 20 February 2028: Licence 082 (Harbour office 2)
> - 24 February 2028: Licence 083 (Harbour office 3)
> - 28 February 2028: Licence 084 (Harbour office 4)
> - 3 March 2028: Licence 085 (Harbour office 1)
> - 7 March 2028: Licence 086 (Harbour office 2)
> - 11 March 2028: Licence 087 (Harbour office 3)
> - 15 March 2028: Licence 088 (Harbour office 4)
> - 19 March 2028: Licence 089 (Harbour office 1)
> - 23 March 2028: Licence 090 (Harbour office 2)
> - 27 March 2028: Licence 091 (Harbour office 3)
> - 31 March 2028: Licence 092 (Harbour office 4)
> - 4 April 2028: Licence 093 (Harbour office 1)
> - 8 April 2028: Licence 094 (Harbour office 2)
> - 12 April 2028: Licence 095 (Harbour office 3)
> - 16 April 2028: Licence 096 (Harbour office 4)
> - 20 April 2028: Licence 097 (Harbour office 1)
> - 24 April 2028: Licence 098 (Harbour office 2)
> - 28 April 2028: Licence 099 (Harbour office 3)
> - 2 May 2028: Licence 100 (Harbour office 4)
> - 6 May 2028: Licence 101 (Harbour office 1)
> - 10 May 2028: Licence 102 (Harbour office 2)
> - 14 May 2028: Licence 103 (Harbour office 3)
> - 18 May 2028: Licence 104 (Harbour office 4)
> - 22 May 2028: Licence 105 (Harbour office 1)
> - 26 May 2028: Licence 106 (Harbour office 2)
> - 30 May 2028: Licence 107 (Harbour office 3)
> - 3 June 2028: Licence 108 (Harbour office 4)
> - 7 June 2028: Licence 109 (Harbour office 1)
> - 11 June 2028: Licence 110 (Harbour office 2)
> - 15 June 2028: Licence 111 (Harbour office 3)
> - 19 June 2028: Licence 112 (Harbour office 4)
> - 23 June 2028: Licence 113 (Harbour office 1)
> - 27 June 2028: Licence 114 (Harbour office 2)
> - 1 July 2028: Licence 115 (Harbour office 3)
> - 5 July 2028: Licence 116 (Harbour office 4)
> - 9 July 2028: Licence 117 (Harbour office 1)
> - 13 July 2028: Licence 118 (Harbour office 2)
> - 17 July 2028: Licence 119 (Harbour office 3)
> - 21 July 2028: Licence 120 (Harbour office 4)
>
> If a certificate you hold is not here, send it and we will add it. If a date here is not what your certificate says, tell us before it comes near.
>
> Regards,
> Anjali Deshpande
> Duedate Desk

---

## 2. Licence 001: last reminder, due 7 March 2027

- Story date: 2027-03-06 10:20
- To: zoya@harbourfoods.example
- From: con_desk
- About: rc_item Licence 001
- Purpose: service
- Prepared by: step 5: the workflow reminder-run ran
- Released by: step 7: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello Zoya Merchant,
>
> Licence 001 (Harbour office 1) is due on 7 March 2027, and this is the last reminder we have for it before the date. Nothing has reached us.
>
> Your list names no documents for this item, so ask whoever files it for you what it needs.
> We read this date on https://harbour-dates.example/001 on 27 February 2027.
>
> Reply with the acknowledgement number and the day the moment it is done. If the date has moved by a notification, send us the notification's number and the new date and we will record both.
>
> Regards,
> Anjali Deshpande
> Duedate Desk

---

## 3. Licence 003: due 31 March 2027

- Story date: 2027-03-07 10:20
- To: zoya@harbourfoods.example
- From: con_desk
- About: rc_item Licence 003
- Purpose: service
- Prepared by: step 5: the workflow reminder-run ran
- Released by: step 7: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello Zoya Merchant,
>
> Licence 003 (Harbour office 3) is due on 31 March 2027, and we have no acknowledgement for it yet.
>
> Your list names no documents for this item, so ask whoever files it for you what it needs.
> We read this date on https://harbour-dates.example/003 on 27 February 2027.
>
> When it is done, reply with the acknowledgement number or the licence number, and the day it was done, and we will keep it and stop reminding you. We do not file for you; your accountant or you do.
>
> Regards,
> Anjali Deshpande
> Duedate Desk

---

## 4. Licence 002: still due 19 March 2027

- Story date: 2027-03-08 10:20
- To: zoya@harbourfoods.example
- From: con_desk
- About: rc_item Licence 002
- Purpose: service
- Prepared by: step 5: the workflow reminder-run ran
- Released by: step 7: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello Zoya Merchant,
>
> Licence 002 (Harbour office 2) is due on 19 March 2027, and we still have no acknowledgement for it.
>
> Your list names no documents for this item, so ask whoever files it for you what it needs.
> We read this date on https://harbour-dates.example/002 on 27 February 2027.
>
> If it has been done, reply with the acknowledgement number and the day. If not, now is the time to give the documents it needs to whoever files it for you.
>
> Regards,
> Anjali Deshpande
> Duedate Desk
