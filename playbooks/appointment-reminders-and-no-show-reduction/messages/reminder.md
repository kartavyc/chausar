---
id: reminder
title: Reminder two hours before
channel: whatsapp
audience: client_customer
purpose: A short reminder of today's appointment from the practice's own number, with a way to confirm or cancel. It is the WhatsApp template appointment_reminder filled in, word for word, so the practice submits exactly this wording to WhatsApp once.
approval: always
variables: [fields, practice]
---
Hello {{ fields.client_name }}, this is {{ practice.name }}. A reminder of your appointment on {{ datetime(fields.starts_at) }}.

Reply YES to confirm, or CANCEL if you cannot come so we can offer the time to someone else. Reply STOP to receive no more reminders.
