/** Match the agent tool list. A trailing wildcard matches a prefix. */
export function allowsTool({ tools }: { tools?: string[] }, name: string) {
  return (
    !tools?.length ||
    tools.some((tool) => tool === name || (tool.endsWith("*") && name.startsWith(tool.slice(0, -1))))
  );
}
