import { flattenRowsToMax, type Row } from "./trackLayoutRows";

interface ConsoleInformationChannelType {
  offset?: number;
  count?: number;
  name?: string;
  shortName?: string;
  type?: number;
}

interface ConsoleInformation {
  channelTypes?: ConsoleInformationChannelType[];
}

/** Channel names by editor number: index 0 is "Ch 1" / "Bus 1". Empty string = no name. */
export interface ChannelNames {
  inputs: string[];
  buses: string[];
}

export interface MixerReading {
  info: unknown;
  names: ChannelNames;
}

const NAME_PATH = /^\/console\/data\/get\/ch\.(\d+)\.cfg\.name(\/val)?$/;

/** Offsets of the input and bus channels among all of the mixer's channels. */
function channelRanges(info: unknown) {
  const types = (info as ConsoleInformation | null)?.channelTypes ?? [];
  const { inputCount, busCount } = inferCountsFromInformation(info);
  const offsetOf = (type: number) => types.find((ct) => ct?.type === type)?.offset;
  const range = (offset: number | undefined, count: number) =>
    offset === undefined ? [] : Array.from({ length: count }, (_, i) => offset + i);
  return { inputs: range(offsetOf(0), inputCount), buses: range(offsetOf(4), busCount) };
}

/** Reads `/console/information`, then the input and bus names, over a direct WebSocket from
 * the frontend (viable since `tauri.conf.json`'s CSP is unset). Rejects only when the
 * information never arrives; names still missing at the timeout stay empty. */
export async function readMixer(wsUrl: string, timeoutMs = 2500): Promise<MixerReading> {
  return await new Promise((resolve, reject) => {
    let settled = false;
    let info: unknown;
    let ranges: ReturnType<typeof channelRanges> | null = null;
    const names = new Map<number, string>();
    const pending = new Set<number>();
    const ws = new WebSocket(wsUrl);

    const timer = setTimeout(() => {
      if (ranges) finish();
      else fail("Timeout while waiting for /console/information");
    }, timeoutMs);

    function close(): boolean {
      if (settled) return false;
      settled = true;
      clearTimeout(timer);
      try {
        ws.close();
      } catch {
        // ignore
      }
      return true;
    }

    function fail(message: string) {
      if (close()) reject(new Error(message));
    }

    function finish() {
      if (!close()) return;
      const named = (channels: number[]) => channels.map((ch) => names.get(ch) ?? "");
      resolve({ info, names: { inputs: named(ranges!.inputs), buses: named(ranges!.buses) } });
    }

    const get = (path: string) => ws.send(JSON.stringify({ path, method: "GET" }));

    ws.addEventListener("open", () => get("/console/information"));

    ws.addEventListener("message", (evt: MessageEvent) => {
      if (settled) return;
      try {
        const msg = JSON.parse(typeof evt.data === "string" ? evt.data : String(evt.data));
        if (!ranges) {
          if (msg?.path !== "/console/information") return;
          info = msg.body ?? msg;
          ranges = channelRanges(info);
          for (const ch of [...ranges.inputs, ...ranges.buses]) {
            pending.add(ch);
            get(`/console/data/get/ch.${ch}.cfg.name/val`);
          }
        } else {
          const match = NAME_PATH.exec(String(msg?.path));
          if (!match) return;
          names.set(Number(match[1]), String(msg.body?.value ?? "").trim());
          pending.delete(Number(match[1]));
        }
        if (pending.size === 0) finish();
      } catch {
        // ignore non-JSON
      }
    });

    ws.addEventListener("error", () => {
      if (ranges) finish();
      else fail("Failed to connect to Mixing Station WebSocket");
    });
  });
}

function clampInt(n: number, min: number, max: number): number {
  if (!Number.isFinite(n)) return min;
  return Math.max(min, Math.min(max, Math.trunc(n)));
}

/** Ported from `app/renderer/renderer.js:1281-1318`: prefer numeric `channelTypes[].type`
 * (0=input, 4=bus, stable across mixers), fall back to name/shortName substring matching,
 * then offset-0 / first-remaining heuristics. */
export function inferCountsFromInformation(info: unknown): {
  inputCount: number;
  busCount: number;
} {
  const types = Array.isArray((info as ConsoleInformation)?.channelTypes)
    ? (info as ConsoleInformation).channelTypes!
    : [];
  const normalized = types
    .filter((ct) => ct && Number.isFinite(ct.offset) && Number.isFinite(ct.count))
    .map((ct) => ({
      offset: ct.offset as number,
      count: ct.count as number,
      name: String(ct.name || "").toLowerCase(),
      shortName: String(ct.shortName || "").toLowerCase(),
      type: Number.isFinite(ct.type) ? (ct.type as number) : null,
    }))
    .sort((a, b) => a.offset - b.offset);

  const pick = (re: RegExp) => normalized.find((ct) => re.test(ct.name) || re.test(ct.shortName));

  const inputsByType = normalized.find((ct) => ct.type === 0);
  const inputsByName = pick(/\binput\b|\bin\b/);
  const inputsByOffset0 = normalized.find((ct) => ct.offset === 0);
  const inputs = inputsByType || inputsByName || inputsByOffset0 || normalized[0];

  const busesByType = normalized.find((ct) => ct.type === 4);
  const busesByName = pick(/\bbus\b/);
  const busesFallback = pick(/\bmix\b|\baux\b/);
  const buses =
    busesByType ||
    busesByName ||
    busesFallback ||
    normalized.find((ct) => ct.offset !== (inputs?.offset ?? -1) && ct.count > 0);

  const inputCount = inputs ? clampInt(inputs.count, 1, 512) : 32;
  const busCount = buses ? clampInt(buses.count, 1, 512) : 16;

  return { inputCount, busCount };
}

/** Editor totals for the connected mixer, or null when it reports no channel types (so the
 * 32/16 fallback never replaces a known total). A total never drops below a number the layout
 * or the sends already use, so reading the mixer alone never alters either. */
export function totalsFromMixer(
  info: unknown,
  inputRows: Row[],
  busRows: Row[],
  sends: number[]
): { inputTotalCount: number; busTotalCount: number } | null {
  const types = (info as ConsoleInformation | null)?.channelTypes;
  if (!Array.isArray(types) || types.length === 0) return null;
  const { inputCount, busCount } = inferCountsFromInformation(info);
  return {
    inputTotalCount: Math.max(inputCount, flattenRowsToMax(inputRows)),
    busTotalCount: Math.max(busCount, flattenRowsToMax(busRows), ...sends),
  };
}
