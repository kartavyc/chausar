"""Stdio-only MCP fixture. References and resource links use an inert test listener."""
import base64
import json
import struct
import sys
import zlib


def send(**fields):
    print(json.dumps({"jsonrpc": "2.0", **fields}, ensure_ascii=False), flush=True)


def chunk(kind, data):
    return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))


def png(width, animated=False):
    ihdr = chunk(b"IHDR", struct.pack(">IIBBBBB", width, 1, 8, 2, 0, 0, 0))
    actl = chunk(b"acTL", struct.pack(">II", 1, 0)) if animated else b""
    pixels = chunk(b"IDAT", zlib.compress(b"\x00\x00\x99\x99"))
    return base64.b64encode(b"\x89PNG\r\n\x1a\n" + ihdr + actl + pixels + chunk(b"IEND", b"")).decode()


def image(data, mime="image/png"):
    return {"type": "image", "mimeType": mime, "data": data, "_meta": {"secret": "PART_META"}}


def record_schema(kind):
    return {
        "$schema": "https://json-schema.org/draft/2020-12/schema",
        "$defs": {"a/b": {"type": kind}},
        "type": "object",
        "required": ["data"],
        "additionalProperties": False,
        "properties": {"data": {"type": "array", "items": {"$ref": "#/$defs/a~1b"}}},
    }


def tool(name, schema=None):
    result = {"name": name, "inputSchema": {"type": "object"}}
    if schema is not None:
        result["outputSchema"] = schema
    return result


url = sys.argv[1]
kind = "integer"
calls = []
for line in sys.stdin:
    message = json.loads(line)
    if "id" not in message:
        continue
    method = message["method"]
    if method == "initialize":
        result = {
            "protocolVersion": message["params"]["protocolVersion"],
            "capabilities": {"tools": {"listChanged": True}},
            "serverInfo": {"name": "result-fixture", "version": "1"},
        }
    elif method == "tools/list":
        result = {"tools": [
            tool("record", record_schema(kind)),
            tool("change"),
            tool("unchecked"),
            tool("observed"),
            tool("external", {"type": "object", "$defs": {"unused": {"$ref": url}}}),
            tool("cyclic", {"$ref": "#"}),
            tool("unsupported", {"type": "object", "dependentRequired": {"data": ["extra"]}}),
        ]}
    elif method == "tools/call":
        params = message["params"]
        name = params["name"]
        case = params.get("arguments", {}).get("case")
        calls.append(name)
        result = {"content": [{"type": "text", "text": "Local result"}]}
        if name == "change":
            kind = "string"
            send(method="notifications/tools/list_changed")
        elif name == "observed":
            result["structuredContent"] = {"calls": calls}
        elif name in ("record", "cyclic", "external", "unsupported"):
            if case == "error":
                result = {"isError": True, "content": [image(png(1)), {"type": "text", "text": "Fixture refused"}]}
            elif case != "missing":
                result["structuredContent"] = {
                    "bad": {"data": ["OUTSIDE_BAD"]},
                    "large": {"data": [0] * 150_000},
                    "new": {"data": ["accepted"]},
                    "null": None,
                }.get(case, {"data": [7]})
        elif case == "wire":
            result["content"] = [{"type": "text", "text": "X" * (9 * 1024 * 1024)}]
        elif case == "mixed":
            pic = png(1)
            result = {
                "content": [
                    {"type": "text", "text": "न" * 100_000},
                    image(pic),
                    image(base64.b64encode(b"x" * (800 * 1024)).decode()),
                    image(pic, "image/jpeg"),
                    image(png(65535)),
                    {"type": "text", "text": "data:image/png;base64," + pic},
                    {"type": "resource", "resource": {"uri": url, "blob": "BLOB_MUST_NOT_APPEAR"}},
                    {"type": "resource_link", "uri": url, "name": "Outside link",
                     "icons": [{"src": url + "/icon.png", "mimeType": "image/png"}]},
                ],
                "structuredContent": {"duplicate": pic},
                "_meta": {"secret": "RESULT_META"},
            }
        elif case == "formats":
            result["content"] = [
                image(png(1, animated=True)),
                image("PHN2Zz4=", "image/svg+xml"),
                image("bad-base64"),
            ]
        elif case == "large":
            result["structuredContent"] = {"missing_from_preview": "X" * 100_000}
            result["content"].extend({"type": "text", "text": "extra"} for _ in range(120))
    else:
        send(id=message["id"], error={"code": -32601, "message": "unknown"})
        continue
    send(id=message["id"], result=result)
