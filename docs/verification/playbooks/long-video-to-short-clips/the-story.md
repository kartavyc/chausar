# Verification for long video to short clips

The supplied CLI passed the strict check with zero errors, warnings or blocked items. The check used isolated homes, scripted model answers, fictional producers and sandbox mail.

| Scenario | Passed steps | Sandbox emails |
| --- | ---: | ---: |
| paper-bench | 57 | 4 |
| key-collision | 14 | 0 |
| rights-and-review | 22 | 0 |

## Delivery evidence

The normal scenario created edition 1 with two MP4s, two SRTs and a review index. It read both SRTs back and compared the exact cue text and timing. It compared the generated index digest and matched the filenames and source timecodes in the email. The workflow recorded file IDs, versions and digests in the private inventory.

The producer’s fictional correction removed the test-tab clip and clarified the grain clip title. Edition 2 kept a separate versioned index. An old-edition reply, a second correction and acceptance without confirming the quote all left the pack pending. Written acceptance of edition 2 made one INR 4,800 invoice draft eligible. Repeating the run on the same day and the next day produced no extra delivery email, and repeated billing produced no extra draft.

The other scenarios refused uncleared media and unresolved claims and sponsorship. They excluded an overlapping window, held an invalid caption cue and a changed MP4, and required a separate owner decision after playback. One pack was prepared with email disabled. A duplicate folder key was held and a withdrawal stopped a pending note before release.

The test MP4s are small, silent color fields. Their files and digests are real. Local ffprobe confirmed one video stream per file and 1080 × 1920 exports of 22, 24 and 22 seconds. Dialogue, loudness entries, language review and playback approvals are scripted. Working with real recordings requires the manual local media checks described in the playbook. No outside service was contacted.

The fee is a test input. Costs and minutes in the economics model are estimates to replace with the first ten jobs’ logs. Competitor prices, publishing limits and tool licences remain items for the operator to verify before relying on them.

## Sandbox correspondence

### 1. A pilot for Paper Bench Studio

- Date 2026-12-16 15:40
- To `studio@paperbench.example`
- From sandbox mailbox `con_clipdesk`
- Prepared by step 3: the workflow find-clip-producers ran
- Released by step 4: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello Benita Vale,
>
> I'm following up on your invitation about a long paper-folding tutorial in the release queue. We prepare short vertical edits from one recording you supply and have permission to reuse. You can review the source moments first, then check the finished files, speaker framing and captions before you decide what to publish.
>
> If you would like a pilot quote, please tell me which recording you have in mind, its length and language, and who reviews the edits for you.
>
> Regards,
> Kavya Sen
> Panel Finch Studio
>
> Reply “stop” if you would prefer to leave it here.

### 2. A recording clip pack for Paper Bench Studio

- Date 2026-12-17 15:40
- To `studio@paperbench.example`
- From sandbox mailbox `con_clipdesk`
- Prepared by step 8: the workflow offer-clip-pack ran
- Released by step 9: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)

> Hello Benita Vale,
>
> For the pilot, choose one recording of up to 90 minutes and agree a target of one to six clips with us before editing. Please send the original video by the private route we agree, with written permission for clip reuse from everyone in the material. Send your glossary for names and mixed-language speech, the destination and the name of the person who can approve the pack.
>
> After editing, you receive vertical MP4s, an SRT for each clip, titles and posting copy, and a timestamp index. We include one consolidated round of changes. If we find fewer usable moments than planned, we ask you to agree the shorter pack and fee before you accept it. You decide when and where to publish.
>
> The fee for an accepted pack is ₹4,800. Payment is due 14 days after the invoice date. The pilot uses original cleared speech only.
>
> If that suits your recording, reply with the brief and preferred private transfer method.
>
> Regards,
> Kavya Sen
> Panel Finch Studio

### 3. Folding with the grain | clip pack v1

- Date 2026-12-17 15:50
- To `benita@paperbench.example`
- From sandbox mailbox `con_clipdesk`
- Prepared by step 19: the workflow prepare-clip-pack ran
- Released by step 24: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)
- Attachment review-index.txt (1 KB)

> Hello Benita Vale,
>
> The attached index lists the clips ready for private review. Open the matching files through our agreed transfer route. Please reply with one written decision naming this edition and the clip IDs. For changes, send one list with the clip ID, the time within that clip and what you want corrected. If the pack is shorter than agreed, please confirm the revised scope and quoted fee when you accept it.
>
> Edition 1 • 2 of 2 planned clips
>
> sketch • Find the grain before you fold
> clip-sketch.mp4 and clip-sketch.srt
> Source 00:00:13,000 to 00:00:35,000 (22 s cut)
> Posting copy: Benita marks the grain direction for this paper weight before folding.
>
> tabs • Check the cover with two test tabs
> clip-tabs.mp4 and clip-tabs.srt
> Source 00:00:51,000 to 00:01:15,000 (24 s cut)
> Posting copy: Two matching tabs give a quick check before fitting the cover.
>
> The posting copy is included for your own use. You decide if and when the clips go live.
>
> Regards,
> Kavya Sen
> Panel Finch Studio

### 4. Folding with the grain | clip pack v2

- Date 2026-12-18 15:50
- To `benita@paperbench.example`
- From sandbox mailbox `con_clipdesk`
- Prepared by step 41: the workflow prepare-clip-pack ran
- Released by step 42: the scenario approved every waiting text in place of the owner (a test approval, not the owner's)
- Attachment review-index.txt (1 KB)

> Hello Benita Vale,
>
> The attached index lists the clips ready for private review. Open the matching files through our agreed transfer route. Please reply with one written decision naming this edition and the clip IDs. For changes, send one list with the clip ID, the time within that clip and what you want corrected. If the pack is shorter than agreed, please confirm the revised scope and quoted fee when you accept it.
>
> Edition 2 • 1 of 2 planned clips
> Shortfall: The producer put the test-tab clip aside for the next release.
>
> sketch • Mark the grain before the first fold
> clip-sketch.mp4 and clip-sketch.srt
> Source 00:00:13,000 to 00:00:35,000 (22 s cut)
> Posting copy: Benita marks the grain direction for this paper weight before folding.
>
> The posting copy is included for your own use. You decide if and when the clips go live.
>
> Regards,
> Kavya Sen
> Panel Finch Studio
