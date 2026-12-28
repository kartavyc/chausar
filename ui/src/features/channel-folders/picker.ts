type Invocation = (
  name: "choose_channel_folder",
  args: {
    server: string;
    workspace: string;
    hindi: boolean;
  },
) => Promise<string | null>;

type Link = { url: string; token: string };

export function isDesktopHost(server: Link, host?: Link & { platform?: string }) {
  return (
    host?.platform === "desktop" &&
    host.url === server.url &&
    host.token === server.token &&
    /^http:\/\/127\.0\.0\.1:[0-9]+$/.test(server.url)
  );
}

export function folderPicker(server: Link, workspace: string) {
  if (!isDesktopHost(server, window.__CHAUSAR__)) return;
  const invoke = (window.__TAURI__ as { core?: { invoke?: Invocation } } | undefined)?.core?.invoke;
  if (invoke)
    return (hindi: boolean) => invoke("choose_channel_folder", { server: server.url, workspace, hindi });
}
