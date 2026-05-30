// Roundtrip coverage for baml_sdk/maps — ported from test_maps.py.
import "./baml_sdk";
import { describe, it, expect } from "@jest/globals";
import {
  Sentiment,
  Resume,
  MapContainer,
  round_trip_simple_map,
  round_trip_enum_keyed_map,
  round_trip_list_valued_map,
  round_trip_sentiment,
  round_trip_resume,
  round_trip_map_container,
} from "./baml_sdk/maps";

describe("roundtrip maps", () => {
  it("round_trip_simple_map", () =>
    expect(round_trip_simple_map({ a: 1, b: 2 })).toEqual({ a: 1, b: 2 }));
  it("round_trip_enum_keyed_map", () => {
    const m = { [Sentiment.Positive]: new Resume({ name: "up" }) };
    expect(round_trip_enum_keyed_map(m as any)).toEqual(m);
  });
  it("round_trip_list_valued_map", () =>
    expect(round_trip_list_valued_map({ k: [1, 2] })).toEqual({ k: [1, 2] }));
  it("round_trip_sentiment", () =>
    expect(round_trip_sentiment(Sentiment.Positive)).toBe(Sentiment.Positive));
  it("round_trip_resume", () => {
    const r = new Resume({ name: "n" });
    expect(round_trip_resume(r)).toEqual(r);
  });
  it("round_trip_map_container", () => {
    const c = new MapContainer({
      simple: { a: 1 },
      enum_keyed: { [Sentiment.Negative]: new Resume({ name: "dn" }) } as any,
      list_valued: { k: [3] },
    });
    expect(round_trip_map_container(c)).toEqual(c);
  });
});
