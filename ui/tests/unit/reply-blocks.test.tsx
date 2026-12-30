import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import { prefs } from "@/kit/prefs";
import { AddQuote } from "@/features/chat/quote-context";
import {
  changedFormCount,
  formHasSecretValues,
  formatReplyFormQuote,
  formatReplyTableQuote,
  hasSecretValue,
  initialFormValues,
  isCalendarDate,
  parseReplyForm,
  parseReplyTable,
  tableFilterValues,
  toDataViewTable,
  validateReplyForm,
} from "@/features/chat/reply-blocks";
import ReplyForm from "@/features/chat/reply-form";
import ReplyTable from "@/features/chat/reply-table";

const sampleForm = {
  title: "Workshop brief",
  description: "Adjust details before adding your answers to the draft.",
  fields: [
    { id: "topic", label: "Topic", kind: "text", required: true, value: "Portfolio review" },
    {
      id: "format",
      label: "Format",
      kind: "segmented",
      required: true,
      options: ["Online", "In person", "Hybrid"],
      value: "Online",
    },
    {
      id: "package",
      label: "Package",
      kind: "choice",
      required: true,
      options: [
        { label: "Standard", hint: "90 minutes with live critique" },
        { label: "Deep dive", hint: "Two sessions and written notes" },
      ],
      value: "Standard",
    },
    {
      id: "seats",
      label: "Seats",
      kind: "number",
      required: true,
      min: 1,
      max: 50,
      unit: "people",
      value: 12,
    },
    { id: "date", label: "Date", kind: "date", value: "2027-02-14" },
    { id: "city", label: "City", kind: "select", options: ["Bengaluru", "Pune", "Jaipur"], value: "Pune" },
    {
      id: "extras",
      label: "Materials",
      kind: "multi_select",
      options: ["Slides", "Workbook", "Recording"],
      value: ["Slides"],
    },
    { id: "email", label: "Contact email", kind: "email", value: "meera@sample.example" },
    { id: "phone", label: "Phone", kind: "phone", value: "+91 98000 12345" },
    { id: "notes", label: "Notes", kind: "long_text", placeholder: "Anything else" },
    { id: "remind", label: "Send reminder", kind: "checkbox", value: true },
  ],
};

const sampleTable = {
  title: "Print vendors",
  description: "Choose one or more vendors to quote.",
  selection: "multiple",
  filterBy: "city",
  columns: [
    { key: "vendor", label: "Vendor" },
    { key: "city", label: "City" },
    { key: "price", label: "Price", numeric: true },
    { key: "days", label: "Days", numeric: true },
    { key: "express", label: "Express" },
  ],
  rows: [
    {
      vendor: "Pine Press",
      city: "Bengaluru",
      price: { minor: 245000, currency: "INR" },
      days: 2,
      express: true,
    },
    {
      vendor: "Fern Print",
      city: "Pune",
      price: { minor: 185000, currency: "INR" },
      days: 4,
      express: false,
    },
    {
      vendor: "Cedar Works",
      city: "Bengaluru",
      price: { minor: 220000, currency: "INR" },
      days: 2,
      express: true,
    },
  ],
};

describe("reply form blocks", () => {
  it("parses all supported field kinds, tracks changes and formats deliberate replies", () => {
    const spec = parseReplyForm(JSON.stringify(sampleForm));
    expect(spec).toBeDefined();
    const initial = initialFormValues(spec!);
    expect(changedFormCount(spec!, initial)).toBe(0);
    expect(validateReplyForm(spec!, initial)).toEqual({});

    const edited = {
      ...initial,
      topic: "Design critique\nExtra",
      format: "Hybrid",
      seats: "20",
      extras: ["Slides", "Recording"],
      notes: "Need projector\nShare room link",
      remind: false,
    };
    expect(changedFormCount(spec!, edited)).toBe(6);
    expect(validateReplyForm(spec!, edited)).toEqual({});
    expect(formatReplyFormQuote(spec!, edited)).toBe(
      [
        "Workshop brief",
        "Topic: Design critique Extra",
        "Format: Hybrid",
        "Package: Standard",
        "Seats: 20 people",
        "Date: 2027-02-14",
        "City: Pune",
        "Materials: Slides, Recording",
        "Contact email: meera@sample.example",
        "Phone: +91 98000 12345",
        "Notes: Need projector / Share room link",
        "Send reminder: No",
      ].join("\n"),
    );
  });

  it("validates required fields, numeric bounds, real calendar dates, email and phone", () => {
    expect(isCalendarDate("2028-02-29")).toBe(true);
    expect(isCalendarDate("2027-02-29")).toBe(false);
    expect(isCalendarDate("2027-02-30")).toBe(false);

    const spec = parseReplyForm(
      JSON.stringify({
        title: "Intake",
        fields: [
          { id: "name", label: "Name", kind: "text", required: true },
          { id: "qty", label: "Quantity", kind: "number", required: true, min: 2, max: 10 },
          { id: "when", label: "Date", kind: "date", required: true },
          { id: "mail", label: "Email", kind: "email" },
          { id: "tel", label: "Phone", kind: "phone" },
          { id: "items", label: "Items", kind: "multi_select", required: true, options: ["One", "Two"] },
          { id: "agree", label: "Ready to proceed", kind: "checkbox", required: true },
        ],
      }),
    )!;

    const errs = validateReplyForm(spec, {
      name: "   ",
      qty: "1e9999",
      when: "2027-02-30",
      mail: "not-an-email",
      tel: "12",
      items: [],
      agree: false,
    });
    expect(errs).toEqual({
      name: "Name is needed.",
      qty: "Enter a valid number for Quantity.",
      when: "Enter a valid date for Date.",
      mail: "Enter a valid email address for Email.",
      tel: "Enter a valid phone number for Phone.",
      items: "Choose at least one option for Items.",
      agree: "Confirm Ready to proceed.",
    });

    expect(
      validateReplyForm(spec, {
        name: "Asha",
        qty: "1",
        when: "2027-03-10",
        mail: "",
        tel: "",
        items: ["One"],
        agree: true,
      }),
    ).toEqual({
      qty: "Enter a number between 2 and 10.",
    });
  });

  it("rejects sensitive prompts, tool actions, unknown keys, bidi chars and invalid defaults", () => {
    const baseField = { id: "topic", label: "Topic", kind: "text" };
    for (const bad of [
      { ...sampleForm, op: "tasks.create" },
      { ...sampleForm, submit: { op: "tasks.create", input: {} } },
      { ...sampleForm, url: "https://example.invalid" },
      { title: "Enter password", fields: [baseField] },
      { title: "ओटीपी दर्ज करें", fields: [baseField] },
      { title: "चित्र", fields: [{ ...baseField, label: "API कुंजी" }] },
      { title: "चित्र", fields: [{ ...baseField, hint: "एपीआई की दर्ज करें" }] },
      { title: "Ok", fields: [] },
      { title: "Ok", fields: [{ ...baseField, id: "__proto__" }] },
      { title: "Ok", fields: [{ ...baseField, id: "apiKey" }] },
      { title: "Ok", fields: [{ ...baseField, label: "UPI PIN" }] },
      { title: "Ok", fields: [{ ...baseField, hint: "पासवर्ड लिखें" }] },
      { title: "Ok", fields: [{ ...baseField, secret: true }] },
      { title: "Ok", fields: [{ ...baseField, kind: "password" }] },
      { title: "Ok", fields: [{ ...baseField, value: "Bearer secret-token" }] },
      { title: "Ok", fields: [{ ...baseField, label: "Safe\u202e" }] },
      { title: "Ok", fields: [baseField, { ...baseField, id: "TOPIC" }] },
      { title: "Ok", fields: [{ id: "n", label: "Count", kind: "number", min: 5, max: 10, value: 2 }] },
      { title: "Ok", fields: [{ id: "d", label: "Day", kind: "date", value: "2027-02-30" }] },
      { title: "Ok", fields: [{ id: "s", label: "Pick", kind: "select", options: ["A"], value: "B" }] },
      { title: "Ok", fields: [{ id: "g", label: "Mode", kind: "segmented", options: ["Only one"] }] },
      { title: "Ok", fields: [{ id: "c", label: "Choice", kind: "choice", options: ["A", "a"] }] },
      {
        title: "Ok",
        fields: [{ id: "c", label: "Choice", kind: "choice", options: [{ label: "A", url: "https://x" }] }],
      },
    ]) {
      expect(parseReplyForm(JSON.stringify(bad))).toBeUndefined();
    }
    expect(parseReplyForm("not json")).toBeUndefined();
    expect(
      parseReplyForm(
        '{"title":"Big","fields":[{"id":"a","label":"' + "x".repeat(17000) + '","kind":"text"}]}',
      ),
    ).toBeUndefined();
  });

  it("rejects user-entered secret values and omits them from quotes without false positives", () => {
    const spec = parseReplyForm(JSON.stringify(sampleForm))!;
    const initial = initialFormValues(spec);

    for (const secret of [
      "Bearer eyJhbGciOiJIUzI1NiJ9.payload",
      "Basic dXNlcjpzZWNyZXRwYXNzd29yZA==",
      "-----BEGIN PRIVATE KEY-----\nabc",
      "sk-proj-1234567890abcdef",
      "ghp_1234567890abcdef1234",
      "api_key: demo1234567890",
      "password=hunter2",
      "पासवर्ड: 987654",
      "API कुंजी: काल्पनिक",
      "एपीआई की: नमूना",
      "https://alice:s3cr3t@example.invalid/repo",
    ]) {
      expect(hasSecretValue(secret)).toBe(true);
      const dirty = { ...initial, notes: secret };
      expect(formHasSecretValues(spec, dirty)).toBe(true);
      expect(validateReplyForm(spec, dirty)).toEqual({
        notes: "Remove private keys, tokens or passwords from Notes.",
      });
      expect(formatReplyFormQuote(spec, dirty)).not.toContain(secret);
    }

    for (const benign of [
      "Basic plan",
      "Remind attendees to reset their password before class",
      "Contact meera@sample.example",
    ]) {
      expect(hasSecretValue(benign)).toBe(false);
      const safe = { ...initial, notes: benign };
      expect(formHasSecretValues(spec, safe)).toBe(false);
      expect(validateReplyForm(spec, safe)).toEqual({});
      expect(formatReplyFormQuote(spec, safe)).toContain(benign);
    }
  });
});

describe("reply table blocks", () => {
  it("parses typed tables, extracts filter categories and formats selected quotes with notes", () => {
    const spec = parseReplyTable(JSON.stringify(sampleTable));
    expect(spec).toBeDefined();
    expect(tableFilterValues(spec!.rows, "city")).toEqual(["Bengaluru", "Pune"]);
    expect(toDataViewTable(spec!)).toMatchObject({ type: "table", columns: spec!.columns });
    const quote = formatReplyTableQuote(
      spec!,
      [
        {
          cells: ["Pine Press", "Bengaluru", { minor: 245000, currency: "INR" }, 2, true],
          text: ["Pine Press", "Bengaluru", "₹2,450", "2", "Yes"],
        },
      ],
      "Ask for paper samples\nby Friday",
    );
    expect(quote).toBe(
      "Print vendors\nVendor | City | Price | Days | Express\nPine Press | Bengaluru | ₹2,450 | 2 | Yes\nNote: Ask for paper samples by Friday",
    );
    const strippedNote = formatReplyTableQuote(
      spec!,
      [
        {
          cells: ["Pine Press", "Bengaluru", { minor: 245000, currency: "INR" }, 2, true],
          text: ["Pine Press", "Bengaluru", "₹2,450", "2", "Yes"],
        },
      ],
      "Bearer secret-token",
    );
    expect(strippedNote).not.toContain("Bearer");
  });

  it("rejects hidden row fields, unknown keys, sensitive names and unsafe values", () => {
    for (const bad of [
      { ...sampleTable, action: "tasks.create" },
      { ...sampleTable, selection: "all" },
      { ...sampleTable, filterBy: "days" },
      { ...sampleTable, filterBy: "missing" },
      { ...sampleTable, columns: [{ key: "apiKey", label: "Key" }], rows: [{ apiKey: "123" }] },
      { ...sampleTable, columns: [{ key: "__proto__", label: "Bad" }], rows: [{}] },
      {
        ...sampleTable,
        rows: [
          ...sampleTable.rows,
          { vendor: "Hidden", city: "Pune", price: 1, days: 1, express: false, secret: "nope" },
        ],
      },
      {
        ...sampleTable,
        rows: [
          { vendor: "Bad", city: "Pune", price: { minor: 100, currency: "XYZ" }, days: 1, express: false },
        ],
      },
      {
        ...sampleTable,
        rows: [{ vendor: "Bearer abc", city: "Pune", price: 1, days: 1, express: false }],
      },
      {
        ...sampleTable,
        rows: [{ vendor: "Rtl\u202e", city: "Pune", price: 1, days: 1, express: false }],
      },
    ]) {
      expect(parseReplyTable(JSON.stringify(bad))).toBeUndefined();
    }
  });
});

describe("inert rendering and Hindi support", () => {
  it("renders script-like text strictly as escaped literal text in English and Hindi", () => {
    const formSource = JSON.stringify({
      title: "<script>alert(1)</script> Brief",
      fields: [
        { id: "topic", label: "Topic", kind: "text", required: true, value: "<img src=x onerror=alert(1)>" },
      ],
    });
    const formSpec = parseReplyForm(formSource)!;
    const tableSource = JSON.stringify({
      title: "<b>Vendors</b>",
      columns: [{ key: "name", label: "Name" }],
      rows: [{ name: "<script>evil()</script>" }],
    });
    const tableSpec = parseReplyTable(tableSource)!;

    const formHtml = renderToStaticMarkup(
      <AddQuote value={() => {}}>
        <ReplyForm spec={formSpec} source={formSource} messageId="msg_1" />
      </AddQuote>,
    );
    expect(formHtml).toContain("Quote answers in draft");
    expect(formHtml).toContain("Reply to this in draft");
    expect(formHtml).toContain("&lt;img src=x onerror=alert(1)&gt;");
    expect(formHtml).not.toMatch(/<script\b|<img\b/i);

    const readOnlyHtml = renderToStaticMarkup(
      <AddQuote value={null}>
        <ReplyForm spec={formSpec} source={formSource} messageId="msg_1" />
      </AddQuote>,
    );
    expect(readOnlyHtml).toContain("This form is read-only until you can write in this chat.");
    expect(readOnlyHtml).not.toContain("Quote answers in draft");
    expect(readOnlyHtml).not.toContain("Reply to this in draft");

    const tableHtml = renderToStaticMarkup(
      <AddQuote value={() => {}}>
        <ReplyTable spec={tableSpec} source={tableSource} />
      </AddQuote>,
    );
    expect(tableHtml).toContain("&lt;script&gt;evil()&lt;/script&gt;");
    expect(tableHtml).not.toMatch(/<script\b/i);

    const prev = prefs.get();
    try {
      prefs.set({ ...prev, language: "hi" });
      const hiForm = renderToStaticMarkup(
        <AddQuote value={() => {}}>
          <ReplyForm spec={formSpec} source={formSource} messageId="msg_1" />
        </AddQuote>,
      );
      expect(hiForm).toContain("जवाब ड्राफ़्ट में जोड़ें");
      expect(hiForm).toContain("ड्राफ़्ट में इसका जवाब दें");
      expect(hiForm).toContain("जवाब की झलक देखें");
      const hiReadOnly = renderToStaticMarkup(
        <AddQuote value={null}>
          <ReplyForm spec={formSpec} source={formSource} messageId="msg_1" />
        </AddQuote>,
      );
      expect(hiReadOnly).toContain("इस चैट में लिखने की अनुमति मिलने तक यह फ़ॉर्म केवल पढ़ने के लिए है।");
    } finally {
      prefs.set(prev);
    }
  });
});
