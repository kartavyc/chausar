import type { Server } from "node:http";

// Let the OS reserve each address unless a developer needs a specific range.
export function testPort(offset: number) {
  const base = Number(process.env.CHAUSAR_E2E_PORT ?? 0);
  if (!Number.isInteger(base) || base < 0 || base + offset > 65535)
    throw new Error("Choose a valid CHAUSAR_E2E_PORT range or omit it.");
  return base === 0 ? 0 : base + offset;
}

export async function listenLocal(server: Server, port: number) {
  await new Promise<void>((done, fail) => {
    server.once("error", fail);
    server.listen(port, "127.0.0.1", () => {
      server.off("error", fail);
      done();
    });
  });
  const bound = server.address();
  if (!bound || typeof bound === "string") {
    server.close();
    throw new Error("Test service did not bind a local port");
  }
  return bound.port;
}

/** Stop accepting requests before disconnecting the engine's remaining HTTP connections.
 * The engine is torn down after its calendar fixture and can still have a sync in flight.
 */
export function closeLocal(server: Server) {
  return new Promise<void>((resolve, reject) => {
    server.close((error) => (error ? reject(error) : resolve()));
    server.closeAllConnections();
  });
}
