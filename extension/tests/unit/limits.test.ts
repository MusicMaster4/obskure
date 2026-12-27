import { describe, expect, test } from "bun:test";
import { DEFAULT_LENGTH, fitPattern, limitsFrom, parseRules, parseText, type Declared } from "../../src/content/limits";

const declared = (o: Partial<Declared> = {}): Declared => ({ minLength: -1, maxLength: -1, rules: "", pattern: "", text: "", ...o });

describe("passwordrules", () => {
  test("lengths and character classes", () => {
    expect(parseRules("minlength: 10; maxlength: 16; required: lower; required: upper; required: digit;")).toEqual({ min: 10, max: 16, symbols: false });
    expect(parseRules("required: lower, upper; required: digit; allowed: [-_!]")).toEqual({ symbols: true });
    expect(parseRules("required: special")).toEqual({ symbols: true });
    expect(parseRules("")).toEqual({});
    expect(parseRules("maxlength: nonsense; minlength: -3")).toEqual({});
  });
});

describe("rules written for people", () => {
  test("a range and no symbols", () => {
    expect(parseText("Must be between 10 and 16 characters. Letters and numbers only, no special characters.")).toEqual({ min: 10, max: 16, symbols: false });
  });

  test("Portuguese, Spanish, German, French", () => {
    expect(parseText("A senha deve ter de 8 a 12 caracteres")).toEqual({ min: 8, max: 12 });
    expect(parseText("Usa al menos 10 caracteres")).toEqual({ min: 10 });
    expect(parseText("Mindestens 12 Zeichen")).toEqual({ min: 12 });
    expect(parseText("Au moins 9 caractères, sans caractères spéciaux")).toEqual({ min: 9, symbols: false });
  });

  test("maximums", () => {
    expect(parseText("Up to 14 characters")).toEqual({ max: 14 });
    expect(parseText("no more than 30 characters")).toEqual({ max: 30 });
  });

  test("text without numbers says nothing", () => {
    expect(parseText("Choose something you will remember")).toEqual({});
  });
});

describe("the length and symbols to ask for", () => {
  test("20 characters with symbols when nothing is declared", () => {
    expect(limitsFrom(declared())).toEqual({ length: DEFAULT_LENGTH, symbols: true });
  });

  test("maxlength and minlength", () => {
    expect(limitsFrom(declared({ maxLength: 16 }))).toEqual({ length: 16, symbols: true });
    expect(limitsFrom(declared({ minLength: 24 }))).toEqual({ length: 24, symbols: true });
    expect(limitsFrom(declared({ minLength: 8, maxLength: 72 }))).toEqual({ length: 20, symbols: true });
  });

  test("a minimum in the text only counts when it is above the default", () => {
    expect(limitsFrom(declared({ text: "at least 15 characters" })).length).toBe(20);
    expect(limitsFrom(declared({ text: "at least 32 characters" })).length).toBe(32);
  });

  test("the tightest maximum wins, and passwordrules decide symbols before the text", () => {
    expect(limitsFrom(declared({ maxLength: 30, rules: "maxlength: 18", text: "up to 25 characters" })).length).toBe(18);
    expect(limitsFrom(declared({ rules: "allowed: special", text: "no symbols" })).symbols).toBe(true);
    expect(limitsFrom(declared({ text: "Letters and numbers only" })).symbols).toBe(false);
  });

  test("never outside what the app generates", () => {
    expect(limitsFrom(declared({ maxLength: 4 })).length).toBe(8);
    expect(limitsFrom(declared({ minLength: 500 })).length).toBe(128);
  });

  test("a pattern moves the length and drops symbols when it must", () => {
    expect(fitPattern("[A-Za-z0-9]{8,12}", 20, true)).toEqual({ length: 12, symbols: false });
    expect(limitsFrom(declared({ pattern: ".{6,}" }))).toEqual({ length: 20, symbols: true });
    expect(limitsFrom(declared({ pattern: "[a-z" }))).toEqual({ length: 20, symbols: true });
    expect(fitPattern("\\d{4}", 20, true)).toBeNull();
  });
});
