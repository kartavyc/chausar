#!/usr/bin/env python3
"""A small, deliberately unreliable TCP proxy for tests: forwards LISTEN_PORT to TARGET_PORT on
127.0.0.1 and cuts every open connection every CUT_EVERY seconds (and some at random), so clients
must reconnect and resume. Usage: flaky-proxy.py LISTEN_PORT TARGET_PORT [CUT_EVERY]"""
import asyncio, random, sys

listen, target = int(sys.argv[1]), int(sys.argv[2])
cut_every = float(sys.argv[3]) if len(sys.argv) > 3 else 1.5
live = set()
cuts = 0

async def pipe(r, w):
    try:
        while True:
            data = await r.read(4096)
            if not data:
                break
            w.write(data)
            await w.drain()
    except Exception:
        pass
    finally:
        try: w.close()
        except Exception: pass

async def handle(cr, cw):
    try:
        sr, sw = await asyncio.open_connection("127.0.0.1", target)
    except Exception:
        cw.close(); return
    pair = (cw, sw)
    live.add(pair)
    await asyncio.gather(pipe(cr, sw), pipe(sr, cw))
    live.discard(pair)

async def cutter():
    global cuts
    while True:
        await asyncio.sleep(cut_every * random.uniform(0.5, 1.5))
        for cw, sw in list(live):
            for w in (cw, sw):
                try: w.transport.abort()
                except Exception: pass
            cuts += 1
        print(f"cut {cuts}", flush=True)

async def main():
    server = await asyncio.start_server(handle, "127.0.0.1", listen)
    asyncio.create_task(cutter())
    async with server:
        await server.serve_forever()

asyncio.run(main())
