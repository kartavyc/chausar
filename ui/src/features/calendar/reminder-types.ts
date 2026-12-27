type ReminderCalendar = {
  id: string;
  name: string;
  account?: string | null;
  selected: boolean;
  available: boolean;
  checking: boolean;
  issue?: "access" | "connection" | null;
};

type Reminder = {
  id: string;
  calendar_id: string;
  title: string;
  starts_at: number;
  due: boolean;
  untrusted: boolean;
};

type Reminders = { calendars: ReminderCalendar[]; reminders: Reminder[] };

export type CalendarReminderOps = {
  "calendar.private_reminders": { input: Record<string, never>; output: Reminders };
  "calendar.private_reminder_source": {
    input: { calendar_id: string; enabled: boolean };
    output: Reminders;
  };
  "calendar.refresh_private_reminders": { input: Record<string, never>; output: Reminders };
};
