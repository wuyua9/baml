// Coverage for handle-backed stdlib types returned from BAML — ported from
// test_handles.py.
//
// The DECODE direction is fully covered: media (image_from_base64), the
// baml.http.Response status field, and open_file_read returning a typed File.
//
// The ENCODE-back direction for non-media handle-backed types (re-passing a
// `baml.http.Response` / `baml.fs.File` into a wrapper call so engine-side
// state — cursor, connection — persists across separate FFI calls) is
// deferred: it depends on the cross-call handle lifecycle for RustData/heap
// handle kinds, which is Phase-5-deferred bridge/engine work (the media
// handle round-trip works; these other handle kinds do not yet). Those cases
// are skipped with a reason, mirroring how the Python suite skips its own
// riskiest handle-backed shapes.
import "./baml_sdk";
import { describe, it, expect, beforeAll, afterAll } from "@jest/globals";
import * as http from "node:http";
import * as fs from "node:fs";
import * as os from "node:os";
import * as path from "node:path";
import { image_from_base64, http_get_async, open_file_read } from "./baml_sdk/handles";

// 1x1 transparent PNG.
const PNG_B64 =
  "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk" +
  "+M8AAAQEAQB9eIv5AAAAAElFTkSuQmCC";

const REENCODE_REASON =
  "re-encoding a non-media handle-backed value (baml.fs.File / baml.http.Response) " +
  "across FFI calls depends on the Phase-5-deferred cross-call handle lifecycle";

describe("roundtrip handles — media Image.fromBase64", () => {
  it("image_from_base64 roundtrips payload", () => {
    const img: any = image_from_base64(PNG_B64, "image/png");
    expect(img.mimeType()).toBe("image/png");
    expect(img.base64()).toBe(PNG_B64);
  });
});

describe("roundtrip handles — baml.http.Response", () => {
  const HTTP_BODY = "hello from localhost";
  let server: http.Server;
  let url: string;

  beforeAll(async () => {
    server = http.createServer((_req, res) => {
      res.writeHead(200, {
        "Content-Type": "text/plain",
        "Content-Length": String(Buffer.byteLength(HTTP_BODY)),
      });
      res.end(HTTP_BODY);
    });
    await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
    const addr = server.address();
    const port = typeof addr === "object" && addr ? addr.port : 0;
    url = `http://127.0.0.1:${port}/`;
  });

  afterAll(async () => {
    await new Promise<void>((resolve) => server.close(() => resolve()));
  });

  it("http_get decodes the status_code field", async () => {
    // Must be async: the sync path blocks the Node main thread, starving the
    // libuv loop the localhost server runs on (Python runs it in a thread).
    const resp: any = await http_get_async(url);
    expect(resp.status_code).toBe(200);
  });

  it.skip(`http_get response methods + body — ${REENCODE_REASON}`, () => {});
});

describe("roundtrip handles — baml.fs.File", () => {
  let dir: string;
  let filePath: string;

  beforeAll(() => {
    dir = fs.mkdtempSync(path.join(os.tmpdir(), "baml-handles-"));
    filePath = path.join(dir, "digits.txt");
    fs.writeFileSync(filePath, "0123456789");
  });

  afterAll(() => {
    fs.rmSync(dir, { recursive: true, force: true });
  });

  it("open_file_read returns a typed File handle", () => {
    const f: any = open_file_read(filePath);
    expect(f).toBeDefined();
    expect(f.constructor.name).toBe("File");
  });

  it.skip(`cursor state persists across calls — ${REENCODE_REASON}`, () => {});
});
