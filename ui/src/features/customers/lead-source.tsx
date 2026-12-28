import { Select } from "@/kit";
import { leadSource } from "./words";

export function LeadSourceSelect({
  value,
  sources,
  onChange,
  unset = leadSource(null),
  label,
}: {
  value: string | null;
  sources: string[];
  onChange: (value: string | null) => void;
  unset?: string;
  label?: string;
}) {
  const options = value && !sources.includes(value) ? [...sources, value] : sources;
  return (
    <Select
      label={label}
      value={value ? `source:${value}` : "unset"}
      onChange={(choice) => onChange(choice === "unset" ? null : choice.slice("source:".length))}
      options={[
        { value: "unset", label: unset },
        ...options.map((source) => ({ value: `source:${source}`, label: leadSource(source) })),
      ]}
    />
  );
}
