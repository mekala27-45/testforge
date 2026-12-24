// Prepend to the generated TypeScript suite for the bundled choose fixture.
import { deepStrictEqual } from "node:assert/strict";
import { readFileSync } from "node:fs";
import { after } from "node:test";

const observed = [];
const names = ["a", "b", "c"];

function choose(...args) {
  observed.push(args);
  for (const [index, name] of names.entries()) {
    if (args[index] === undefined) throw new TypeError(name + " is missing");
    if (name !== "b" && args[index] === null) throw new TypeError(name + " must not be null");
  }
  const [a, b, c] = args;
  return a && b !== null ? b : c;
}

after(() => {
  const report = JSON.parse(readFileSync(new URL("./cases.json", import.meta.url), "utf8"));
  if (!report.cases.length) throw new Error("empty plan");
  const expected = report.cases.map(({ inputs }) => {
    // Interior omissions need an undefined slot. Trailing omissions shorten the call.
    const end = names.findLastIndex(name => Object.hasOwn(inputs, name)) + 1;
    return names.slice(0, end).map(name => inputs[name]);
  });
  // Compare arrays directly. JSON.stringify would turn undefined into null.
  deepStrictEqual(observed, expected);
});
