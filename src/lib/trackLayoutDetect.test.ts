import { afterEach, describe, expect, it, vi } from "vitest";
import { inferCountsFromInformation, readMixer, totalsFromMixer } from "./trackLayoutDetect";

describe("inferCountsFromInformation", () => {
  it("prefers numeric channelTypes[].type (0=input, 4=bus) when present", () => {
    const info = {
      channelTypes: [
        { offset: 0, count: 32, name: "Input", type: 0 },
        { offset: 32, count: 16, name: "Bus", type: 4 },
      ],
    };
    expect(inferCountsFromInformation(info)).toEqual({ inputCount: 32, busCount: 16 });
  });

  it("falls back to name/shortName substring matching when type is absent", () => {
    const info = {
      channelTypes: [
        { offset: 0, count: 24, name: "Line Input", shortName: "in" },
        { offset: 24, count: 8, name: "Mix Bus", shortName: "bus" },
      ],
    };
    expect(inferCountsFromInformation(info)).toEqual({ inputCount: 24, busCount: 8 });
  });

  it("falls back to offset-0 for inputs when no type/name match", () => {
    const info = {
      channelTypes: [
        { offset: 0, count: 16, name: "Foo" },
        { offset: 16, count: 4, name: "Bar" },
      ],
    };
    expect(inferCountsFromInformation(info).inputCount).toBe(16);
  });

  it("defaults to 32/16 when channelTypes is missing or empty", () => {
    expect(inferCountsFromInformation({})).toEqual({ inputCount: 32, busCount: 16 });
    expect(inferCountsFromInformation(null)).toEqual({ inputCount: 32, busCount: 16 });
  });

  it("clamps detected counts to the 1..512 range", () => {
    const info = { channelTypes: [{ offset: 0, count: 9999, name: "Input", type: 0 }] };
    expect(inferCountsFromInformation(info).inputCount).toBe(512);
  });

  it("ignores entries with non-finite offset or count", () => {
    const info = {
      channelTypes: [
        { offset: 0, count: 32, name: "Input", type: 0 },
        { offset: NaN, count: 99, name: "Junk", type: 4 },
      ],
    };
    expect(inferCountsFromInformation(info)).toEqual({ inputCount: 32, busCount: 16 });
  });
});

describe("totalsFromMixer", () => {
  const mixer = (inputs: number, buses: number) => ({
    channelTypes: [
      { offset: 0, count: inputs, type: 0 },
      { offset: inputs, count: buses, type: 4 },
    ],
  });

  it("takes the counts of the connected mixer", () => {
    expect(totalsFromMixer(mixer(16, 6), [[1]], [[2]], [1, 2])).toEqual({
      inputTotalCount: 16,
      busTotalCount: 6,
    });
  });

  it("never drops below a number the layout or the sends already use", () => {
    expect(totalsFromMixer(mixer(16, 6), [[23, 24]], [[5]], [1, 13])).toEqual({
      inputTotalCount: 24,
      busTotalCount: 13,
    });
  });

  it("is null when the mixer reports no channel types", () => {
    expect(totalsFromMixer({}, [], [], [])).toBeNull();
    expect(totalsFromMixer({ channelTypes: [] }, [], [], [])).toBeNull();
  });
});

describe("readMixer", () => {
  const info = {
    channelTypes: [
      { offset: 0, count: 2, type: 0 },
      { offset: 48, count: 2, type: 4 },
    ],
  };

  function stubMixer(names: Record<number, string>, suffix = "") {
    class FakeSocket {
      listeners: Record<string, (evt: unknown) => void> = {};
      constructor() {
        queueMicrotask(() => this.listeners.open?.({}));
      }
      addEventListener(type: string, fn: (evt: unknown) => void) {
        this.listeners[type] = fn;
      }
      close() {}
      send(raw: string) {
        const { path } = JSON.parse(raw);
        const match = /ch\.(\d+)\.cfg\.name/.exec(path);
        if (match && !(Number(match[1]) in names)) return;
        const reply = match
          ? {
              path: `/console/data/get/ch.${match[1]}.cfg.name${suffix}`,
              body: { format: "val", value: names[Number(match[1])] },
            }
          : { path, body: info };
        queueMicrotask(() => this.listeners.message?.({ data: JSON.stringify(reply) }));
      }
    }
    vi.stubGlobal("WebSocket", FakeSocket);
  }

  afterEach(() => {
    vi.unstubAllGlobals();
    vi.useRealTimers();
  });

  it("returns input and bus names by their editor number", async () => {
    stubMixer({ 0: "Vocal", 1: "", 48: "Vocal IEM", 49: "Drums" });
    expect(await readMixer("ws://x")).toEqual({
      info,
      names: { inputs: ["Vocal", ""], buses: ["Vocal IEM", "Drums"] },
    });
  });

  it("accepts replies that keep the format suffix", async () => {
    stubMixer({ 0: "A", 1: "B", 48: "C", 49: "D" }, "/val");
    expect((await readMixer("ws://x")).names).toEqual({ inputs: ["A", "B"], buses: ["C", "D"] });
  });

  it("keeps the names that arrived when some never do", async () => {
    vi.useFakeTimers();
    stubMixer({ 0: "Vocal" });
    const result = readMixer("ws://x");
    await vi.advanceTimersByTimeAsync(3000);
    expect((await result).names).toEqual({ inputs: ["Vocal", ""], buses: ["", ""] });
  });
});
