import type { FieldDef, TypeDef } from "@/contracts";
import { RecordDialog } from "../records/form";

// A device can have permission to add a contact without access to the schema.
// Keep the original short form available to those devices.
function contact(type: "customer" | "lead"): TypeDef {
  const fields: FieldDef[] = [
    { key: "name", title: "Name", kind: "text", required: true },
    { key: "phone", title: "Phone", kind: "phone" },
    { key: "email", title: "Email", kind: "email" },
  ];
  if (type === "lead") fields.push({ key: "company", title: "Company", kind: "text" });
  else
    fields.push(
      { key: "address", title: "Address", kind: "long_text" },
      { key: "city", title: "City", kind: "text" },
    );
  return { name: type, title: type, plural: type, title_field: "name", fields };
}

export function AddCustomer({
  type,
  kind,
  close,
}: {
  type: "customer" | "lead";
  kind?: TypeDef;
  close: () => void;
}) {
  return <RecordDialog kind={kind?.name === type ? kind : contact(type)} close={close} />;
}
