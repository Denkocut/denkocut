// SPDX-License-Identifier: AGPL-3.0-only
import js from "@eslint/js";
import { defineConfig } from "eslint/config";
import reactHooks from "eslint-plugin-react-hooks";
import tseslint from "typescript-eslint";

export default defineConfig(
  js.configs.recommended,
  tseslint.configs.strictTypeChecked,
  {
    languageOptions: {
      parserOptions: { projectService: true, tsconfigRootDir: import.meta.dirname },
    },
    plugins: { "react-hooks": reactHooks },
    rules: {
      "react-hooks/rules-of-hooks": "error",
      "react-hooks/exhaustive-deps": "error",
      // Style only: it flags every one-line arrow such as `() => setOpen(false)`.
      "@typescript-eslint/no-confusing-void-expression": "off",
      // An async function without await is fine (it keeps an async
      // signature); a forgotten await is caught by no-floating-promises and
      // no-misused-promises.
      "@typescript-eslint/require-await": "off",
      // With noUncheckedIndexedAccess, `xs[i]!` is how an index that is in
      // range by construction (a loop bound, a length check) says so. Where a
      // value can really be missing, check it instead.
      "@typescript-eslint/no-non-null-assertion": "off",
      // Dropping a key from a Record copy is what `delete copy[key]` is for.
      "@typescript-eslint/no-dynamic-delete": "off",
      // Names starting with _ are unused on purpose (as in tsconfig).
      "@typescript-eslint/no-unused-vars": [
        "error",
        {
          argsIgnorePattern: "^_",
          varsIgnorePattern: "^_",
          caughtErrorsIgnorePattern: "^_",
          destructuredArrayIgnorePattern: "^_",
          ignoreRestSiblings: true,
        },
      ],
      // Numbers and booleans read fine in text; objects, null and undefined
      // ("[object Object]", "undefined") are still caught.
      "@typescript-eslint/restrict-template-expressions": [
        "error",
        { allowNumber: true, allowBoolean: true },
      ],
    },
  },
  {
    // Tests read untyped JSON and assert on it; a wrong shape fails the test.
    files: ["src/**/*.test.ts", "src/**/*.test.tsx"],
    rules: {
      "@typescript-eslint/no-unsafe-assignment": "off",
      "@typescript-eslint/no-unsafe-member-access": "off",
      "@typescript-eslint/no-unsafe-call": "off",
      "@typescript-eslint/no-unsafe-argument": "off",
      "@typescript-eslint/no-unsafe-return": "off",
      "@typescript-eslint/no-explicit-any": "off",
    },
  },
);
