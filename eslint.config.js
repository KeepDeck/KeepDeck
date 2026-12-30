import { fileURLToPath } from "node:url";
import js from "@eslint/js";
import globals from "globals";
import tsParser from "@typescript-eslint/parser";
import tsPlugin from "@typescript-eslint/eslint-plugin";
import reactHooks from "eslint-plugin-react-hooks";
import { noCliNames } from "./scripts/lint/noCliNamesRule.mjs";

/**
 * The patterns this codebase refuses, as rules that fail `pnpm lint` and the
 * build (`build` starts with `eslint`); scripts/lint.test.mjs pins each to
 * the files it is for. Each rule here is a decision made once; the code
 * that broke it was fixed, not excused (task-468).
 */

const ROOT = fileURLToPath(new URL(".", import.meta.url));

const TYPESCRIPT = [
  "src/**/*.{ts,tsx}",
  "packages/*/src/**/*.{ts,tsx}",
  "plugins/*/src/**/*.{ts,tsx}",
  "integration/**/*.{ts,tsx}",
];

/** Import patterns more than one block refuses. A later block's
 * `no-restricted-imports` replaces an earlier one's for the files both
 * match, so each block lists every pattern that holds for its files. */
const NO_PLUGIN = {
  regex: "(^|/)plugins/[^/]+/src(/|$)",
  message: "The core imports no plugin: go through the plugin contract.",
};
const NO_INTEGRATION = {
  regex: "(^|/)integration(/|$)",
  message: "Nothing imports from integration/: it is tests, and only tests.",
};
const NO_PRESENTATION_OUTWARD = {
  regex: "(^|/)(app|components)(/|$)|(^|/)ipc(/(?!generated(/|$))|$)",
  message: "Presentation reads domain and its own ports, not app wiring, components or IPC.",
};
const NO_COMPONENTS_IPC = {
  regex: "(^|/)ipc(/(?!generated(/|$))|$)",
  message: "Components receive native capabilities through app ports, not IPC imports.",
};
/**
 * The machines' wire as presentation and components may know it: the types
 * Rust's machines publish, generated into src/ipc/generated, and only their
 * types. A type import is erased at build, so it opens no transport. The
 * door is for a code a view passes on or maps (a status, a priority), and
 * for a published view handed through as it stands. A view branching on a
 * machine's facts is still a rule in the wrong place, which no lint sees,
 * and a same-shaped copy of a wire type "for the views" is the copy this
 * door exists to make needless. The values written there (examples,
 * constants) stay out of production views: a view reads a published fact.
 * Its tests may take the examples, to be tested on what Rust publishes.
 */
const WIRE_TYPES_ONLY = {
  regex: "(^|/)ipc/generated(/|$)",
  allowTypeImports: true,
  message: "Presentation and components take the generated wire's types only; a view reads a published fact, never a value written there.",
};
const COMPONENT_TESTS = [
  "**/*.test.{ts,tsx}",
  "**/*.test-support.{ts,tsx}",
  "**/*testSupport.{ts,tsx}",
  "**/*TestSupport.{ts,tsx}",
  "**/*.fake.{ts,tsx}",
];
const RESOURCE_JS = ["plugins/*/resources/**/*.js"];
/** The root build configs: TypeScript outside the app's own tsconfig (they
 * are tsconfig.node.json's), so they take the rules that need no type
 * information, the ban on suppressions among them. */
const CONFIG_TS = ["*.config.ts"];
/** The plain JavaScript this repo authors outside plugin resources, by the
 * runtime it runs in — which decides the globals it may name (task-582). */
const NODE_JS = ["scripts/**/*.mjs", "eslint.config.js", "src/testing/host/*.mjs", "benchmarks/highlight/*.mjs"];
// The Node launcher in webkit.mjs also defines the functions it sends to WebKit.
const BROWSER_JS = ["src/plugins/bridges/**/*.js", "src-tauri/src/artifacts/refresh.js", "benchmarks/highlight/webkit.mjs"];
/** The reporters' shared wire and the engines shared between Node and a
 * WebKit worker use only the language's own globals. */
const NEUTRAL_JS = ["resources/reporters/**/*.js", "benchmarks/highlight/engines/*.mjs"];
const BAN_TS_COMMENT = ["error", { "ts-expect-error": true, "ts-ignore": true, "ts-nocheck": true, "ts-check": false }];

/**
 * What a production component may take from src/app: a hook (a module named
 * `use*`, at any depth) and the runtime context — the app's public surface
 * for views — plus any type. Everything else in app is wiring a view reaches
 * through one of those.
 */
const COMPONENTS_APP_SURFACE = {
  regex: "(^|/)app/(?!(.*/)?(use[A-Z][^/]*|runtimeContext)$)",
  caseSensitive: true,
  allowTypeImports: true,
  message: "A component reaches app only through a hook (app/**/use*) or runtimeContext; types are free.",
};
/** A component test's one extra door: app/testing, the app as a view test
 * assembles it (task-483). */
const COMPONENT_TESTS_APP_SURFACE = {
  ...COMPONENTS_APP_SURFACE,
  regex: "(^|/)app/(?!(.*/)?(use[A-Z][^/]*|runtimeContext)$|testing$)",
  message: "A component test reaches app through its hooks, runtimeContext, or app/testing; types are free.",
};
const TEST_FILES = ["**/*.test.{ts,tsx}", "**/*.test-support.{ts,tsx}", "**/*[tT]estSupport.{ts,tsx}"];

const JSON_PARSE = 'CallExpression[callee.object.name="JSON"][callee.property.name="parse"]';
const TYPED_RETURN = '[async=false][returnType][returnType.typeAnnotation.type!="TSUnknownKeyword"]';

/** The casts that switch the type checker off, a type declared over
 * JSON.parse's `any` among them — shared because a later block's
 * `no-restricted-syntax` replaces an earlier one's for its files. */
const CAST_BANS = [
  {
    selector: [
      `VariableDeclarator[id.typeAnnotation][id.typeAnnotation.typeAnnotation.type!="TSUnknownKeyword"] > ${JSON_PARSE}.init`,
      `ArrowFunctionExpression${TYPED_RETURN} > ${JSON_PARSE}.body`,
      `:function${TYPED_RETURN} > BlockStatement > ReturnStatement > ${JSON_PARSE}.argument`,
    ].join(", "),
    message: "A type declared over JSON.parse is a cast nothing checks: take `unknown` and a guard, or import the JSON file.",
  },
  {
    selector: "TSAsExpression > TSNeverKeyword, TSTypeAssertion > TSNeverKeyword",
    message: "`as never` switches the type checker off: fix the type, not the cast.",
  },
  {
    selector:
      "TSAsExpression > TSAsExpression.expression > TSUnknownKeyword.typeAnnotation, TSTypeAssertion > TSAsExpression.expression > TSUnknownKeyword.typeAnnotation",
    message: "`as unknown as` switches the type checker off: fix the type, not the cast.",
  },
];

/** The domain's doors, as its block and its run-time loads both refuse them. */
const DOMAIN_DOORS = [
  {
    regex: "^(react|react-dom)(/|$)|^@tauri-apps/",
    message: "The domain is framework-free: no React, no Tauri.",
  },
  {
    regex: "(^|/)(app|ipc|components|presentation)(/|$)",
    message: "The domain depends on nothing outside it: no app wiring, IPC, components or presentation.",
  },
  NO_PLUGIN,
  NO_INTEGRATION,
];

/** @typedef {{ regex: string, message: string }} ImportDoor */
/** @typedef {{ selector: string, message: string }} SyntaxBan */

/**
 * An import pattern's regex as a selector writes it.
 * @param {ImportDoor} pattern
 */
const asSelector = (pattern) => `/${pattern.regex.replaceAll("/", "\\/")}/`;

/**
 * What a file loads at run time — `import()`, `require()` — held to the door
 * `pattern` is for its static imports: the import rules read only `import`
 * and `export … from`.
 * @param {ImportDoor} pattern
 * @returns {SyntaxBan[]}
 */
function loadedAtRunTime(pattern) {
  return [
    { selector: `ImportExpression > Literal.source[value=${asSelector(pattern)}]`, message: pattern.message },
    {
      selector: `CallExpression[callee.name="require"] > Literal.arguments:first-child[value=${asSelector(pattern)}]`,
      message: pattern.message,
    },
  ];
}

/**
 * Test support as production code may never load it: a fixture, a legacy
 * shape a test builds, a value of the wire a test takes — none reaches a
 * production file through a test's own module. A module named `testing`,
 * or under a folder of that name, is test support too: app/testing, the app
 * as a view test assembles it; src/testing, the host harness; and a
 * package's door for tests. So is the test runner itself.
 */
const TEST_SUPPORT = {
  regex: "(\\.test|\\.test-support|[tT]estSupport|\\.fake)(\\.tsx?)?$|(^|/)testing(/|$)|^vitest(/|$)",
  message: "Production code loads no test support: what a test builds stays in tests.",
};
const NO_TEST_SUPPORT = [
  ...["ImportDeclaration", "ExportNamedDeclaration", "ExportAllDeclaration"].map((node) => ({
    selector: `${node} > Literal.source[value=${asSelector(TEST_SUPPORT)}]`,
    message: TEST_SUPPORT.message,
  })),
  ...loadedAtRunTime(TEST_SUPPORT),
];
/** The files that are tests or test support, where a test's module may be
 * loaded: everything else under src/ is production. */
const SRC_TEST_SUPPORT = [...TEST_FILES, "**/*.fake.{ts,tsx}", "src/app/testing.ts", "src/testing/**"];

/**
 * The run-time bans of a block under src/: the casts, the run-time loads of
 * each of the block's import `doors`, and — for `production` files — test
 * support. A later block's `no-restricted-syntax` replaces an earlier one's
 * for the files both match, so every block that sets it builds its list here.
 * @param {{ doors: ImportDoor[], production: boolean, extra?: SyntaxBan[] }} block
 * @returns {["error", ...SyntaxBan[]]}
 */
function syntaxBans({ doors, production, extra = [] }) {
  return ["error", ...CAST_BANS, ...extra, ...doors.flatMap(loadedAtRunTime), ...(production ? NO_TEST_SUPPORT : [])];
}

/** What a component test may load at run time — a dynamic import, a module
 * it mocks — held to the same surface as its static imports. The import
 * rule reads only static imports; vi.mock factories load through import(). */
const APP_OUTSIDE_TEST_SURFACE =
  "/(^|\\/)app\\/(?!(.*\\/)?(use[A-Z][^\\/]*|runtimeContext|runtimeContext\\.test-support)$|testing$)/";
/** The same for a production component, whose surface has no app/testing. */
const APP_OUTSIDE_VIEW_SURFACE = "/(^|\\/)app\\/(?!(.*\\/)?(use[A-Z][^\\/]*|runtimeContext)$)/";
const COMPONENT_RUNTIME_SURFACE = [
  {
    selector: `ImportExpression > Literal.source[value=${APP_OUTSIDE_VIEW_SURFACE}]`,
    message: "A component loads app through its hooks or runtimeContext — at run time too.",
  },
];
const COMPONENT_TEST_RUNTIME_SURFACE = [
  {
    selector: `ImportExpression > Literal.source[value=${APP_OUTSIDE_TEST_SURFACE}]`,
    message: "A component test loads app through its hooks, runtimeContext or app/testing — at run time too.",
  },
  {
    selector: `CallExpression[callee.object.name="vi"][callee.property.name=/^(mock|doMock)$/] > Literal.arguments:first-child[value=${APP_OUTSIDE_TEST_SURFACE}]`,
    message: "A component test mocks app's hooks or runtimeContext, never a module behind them.",
  },
];

export default [
  // What this repo does not author: built bundles, dependencies and build
  // output. Everything else it writes is linted, JavaScript included.
  { ignores: ["**/dist/**", "**/node_modules/**", "**/target/**", "src-tauri/gen/**"] },

  /**
   * The plain JavaScript: the language's recommended rules, with the
   * globals of the runtime each file runs in — so `no-undef` catches a
   * script naming `window`, a bridge naming `process`, and the reporters'
   * wire naming either. Code that builds a function from text has no place
   * in any of them.
   */
  ...[
    [NODE_JS, globals.node],
    [BROWSER_JS, globals.browser],
    [NEUTRAL_JS, {}],
  ].map(([files, runtime]) => ({
    files,
    languageOptions: {
      ecmaVersion: "latest",
      sourceType: "module",
      globals: { ...globals.es2021, ...runtime },
    },
    linterOptions: { noInlineConfig: true },
    rules: {
      ...js.configs.recommended.rules,
      // A key destructured only to leave it out of the rest is the idiom
      // for "everything but", not an unused variable.
      "no-unused-vars": ["error", { ignoreRestSiblings: true }],
      "no-eval": "error",
      "no-implied-eval": "error",
      "no-new-func": "error",
    },
  })),

  {
    files: [...TYPESCRIPT, ...RESOURCE_JS, ...CONFIG_TS],
    languageOptions: { parser: tsParser },
    plugins: { "@typescript-eslint": tsPlugin },
    linterOptions: { noInlineConfig: true },
    rules: {
      // A dynamic boundary gets `unknown` and a guard; `any` silently turns
      // off checking for every operation that follows it.
      "@typescript-eslint/no-explicit-any": "error",
      // Resource JS uses @ts-check to verify its JSDoc. Suppressions would
      // hide mistakes there as surely as they do in TypeScript.
      "@typescript-eslint/ban-ts-comment": BAN_TS_COMMENT,
      // `x!` tells only the compiler that a value is there. A value the code
      // relies on is made present by its type, a guard that fails by name,
      // or in a test by present() from @keepdeck/plugin-api/testing
      // (task-474).
      "@typescript-eslint/no-non-null-assertion": "error",
    },
  },

  {
    files: TYPESCRIPT,
    languageOptions: {
      parser: tsParser,
      parserOptions: {
        projectService: true,
        tsconfigRootDir: ROOT,
      },
    },
    plugins: { "react-hooks": reactHooks },
    linterOptions: {
      // A comment that disables a rule is not a way to pass the lint
      // (task-468): the code is fixed, the rule stays on.
      noInlineConfig: true,
      reportUnusedDisableDirectives: "off",
    },
    rules: {
      // A wire or fixture value becomes its contract type only through a
      // guard/parser; the type-aware rule reads the real types, so an
      // unchecked `as X` fails the build (task-472/489).
      "@typescript-eslint/no-unsafe-type-assertion": "error",
      /**
       * No cast that switches the type checker off. `x as unknown as T`
       * makes anything a `T`; `x as never` makes anything fit anywhere. They
       * were almost always a double built half-way or a type too wide to
       * fake, cast into place (task-433, task-467) — and a member the code
       * then started to use went missing from the double without a word
       * from the compiler. The fix is a narrower port or a whole typed fake.
       */
      "no-restricted-syntax": ["error", ...CAST_BANS],
      // A hook called conditionally or outside a component breaks React's
      // own bookkeeping; nothing here does it, and nothing will.
      "react-hooks/rules-of-hooks": "error",
      // Every effect names what it reads, or keeps the value in a ref when
      // the trigger is deliberately narrower (task-471). No suppressions:
      // `noInlineConfig` above refuses them.
      "react-hooks/exhaustive-deps": "error",
    },
  },

  /**
   * An `any` takes whatever type it is assigned to, passed for or returned
   * as, with no cast to see: in production it is `unknown` until a guard or a parser has
   * read it. Tests are out of it, since vitest's own matchers and recorded
   * calls are `any`; the parsed JSON they read is held by CAST_BANS.
   */
  {
    files: TYPESCRIPT,
    ignores: [...COMPONENT_TESTS, "src/app/testing.ts", "src/testing/**", "integration/**"],
    rules: {
      "@typescript-eslint/no-unsafe-argument": "error",
      "@typescript-eslint/no-unsafe-assignment": "error",
      "@typescript-eslint/no-unsafe-return": "error",
    },
  },

  /**
   * integration/ is the one place the host and a real plugin meet: a test
   * there proves the two sides compose (a plugin's real normalizer driving
   * the real tracker, a plugin's history read by the real scan), and may
   * import both. It is a leaf — packages and plugins import nothing from
   * it, and neither does the core (below).
   */
  {
    files: ["packages/*/src/**/*.{ts,tsx}", "plugins/*/src/**/*.{ts,tsx}"],
    rules: {
      "no-restricted-imports": ["error", { patterns: [NO_INTEGRATION] }],
    },
  },

  /**
   * The core names no plugin: a CLI's knowledge lives in its plugin, reached
   * through the plugin contract. No exception for tests: a core test that
   * needs what a plugin would hand it builds a typed fake through
   * @keepdeck/plugin-api; a test proving the host and a real plugin compose
   * belongs in integration/.
   */
  {
    files: ["src/**/*.{ts,tsx}"],
    rules: {
      "no-restricted-imports": ["error", { patterns: [NO_PLUGIN, NO_INTEGRATION] }],
    },
  },
  /** The same doors at run time; and production code loads no test
   * support. The blocks below that set `no-restricted-syntax` for their
   * own files carry both along (`syntaxBans`). */
  {
    files: ["src/**/*.{ts,tsx}"],
    rules: { "no-restricted-syntax": syntaxBans({ doors: [NO_PLUGIN, NO_INTEGRATION], production: false }) },
  },
  {
    files: ["src/**/*.{ts,tsx}"],
    ignores: SRC_TEST_SUPPORT,
    rules: { "no-restricted-syntax": syntaxBans({ doors: [NO_PLUGIN, NO_INTEGRATION], production: true }) },
  },

  /**
   * The core names no CLI (task-514): not the host, not the plugin contract,
   * not the shared packages. Out of it: plugins/ (where a CLI's knowledge
   * belongs), integration/ (where host and real plugins meet), and tests,
   * whose CLI names are fixture ids — a test of CLI behaviour goes with the
   * production file the rule catches. The files that still leak are listed,
   * each until its task, in scripts/lint/cliNameExemptions.mjs.
   */
  {
    files: ["src/**/*.{ts,tsx}", "packages/*/src/**/*.{ts,tsx}"],
    ignores: COMPONENT_TESTS,
    plugins: { keepdeck: { rules: { "no-cli-names": noCliNames } } },
    rules: {
      "keepdeck/no-cli-names": "error",
    },
  },

  /** Presentation owns pure view policy and port shapes. Its tests follow
   * the same dependency direction, using domain fixtures and port fakes. */
  {
    files: ["src/presentation/**/*.{ts,tsx}"],
    rules: {
      "no-restricted-imports": ["error", { patterns: [NO_PRESENTATION_OUTWARD, NO_PLUGIN, NO_INTEGRATION] }],
    },
  },
  /** Production presentation takes the generated wire's types only. The
   * TypeScript variant tells a type import apart; its own rule id adds to
   * the block above instead of replacing it. */
  {
    files: ["src/presentation/**/*.{ts,tsx}"],
    ignores: TEST_FILES,
    rules: {
      "@typescript-eslint/no-restricted-imports": ["error", { patterns: [WIRE_TYPES_ONLY] }],
    },
  },
  /** Presentation's doors at run time too: a value of the wire is no more
   * a production view's through `import()` than through `import`. */
  {
    files: ["src/presentation/**/*.{ts,tsx}"],
    rules: {
      "no-restricted-syntax": syntaxBans({ doors: [NO_PRESENTATION_OUTWARD, NO_PLUGIN, NO_INTEGRATION], production: false }),
    },
  },
  {
    files: ["src/presentation/**/*.{ts,tsx}"],
    ignores: SRC_TEST_SUPPORT,
    rules: {
      "no-restricted-syntax": syntaxBans({
        doors: [NO_PRESENTATION_OUTWARD, WIRE_TYPES_ONLY, NO_PLUGIN, NO_INTEGRATION],
        production: true,
      }),
    },
  },

  /** A component test may assemble the app and IPC doubles for the view it
   * exercises. Production components receive native capabilities as ports. */
  {
    files: ["src/components/**/*.{ts,tsx}"],
    ignores: COMPONENT_TESTS,
    rules: {
      "no-restricted-imports": ["error", { patterns: [NO_COMPONENTS_IPC, NO_PLUGIN, NO_INTEGRATION] }],
    },
  },

  /**
   * The domain knows nothing of how it is shown, stored or carried: no
   * React, no Tauri, no IPC, no app wiring, no presentation or component —
   * dependencies point inward (the project's design rules). After the core
   * block: a later block's rule replaces an earlier one's, so this one
   * carries the core's pattern too.
   */
  {
    files: ["src/domain/**/*.{ts,tsx}"],
    rules: {
      "no-restricted-imports": [
        "error",
        {
          patterns: DOMAIN_DOORS,
        },
      ],
    },
  },
  /** The domain's doors at run time too. */
  {
    files: ["src/domain/**/*.{ts,tsx}"],
    rules: { "no-restricted-syntax": syntaxBans({ doors: DOMAIN_DOORS, production: false }) },
  },
  {
    files: ["src/domain/**/*.{ts,tsx}"],
    ignores: SRC_TEST_SUPPORT,
    rules: { "no-restricted-syntax": syntaxBans({ doors: DOMAIN_DOORS, production: true }) },
  },

  /**
   * Components are views: they read and act through hooks and the runtime's
   * parts, never through the app's managers and services directly (task-472).
   * The TypeScript variant, which tells a type-only import apart so one
   * passes (from the syntax: it reads no types) — and a rule id of its own,
   * so it adds to the core `no-restricted-imports` blocks above rather than
   * replacing them for these files. A view test holds to the same surface
   * plus one door, app/testing: the real parts it builds, the singletons it
   * seeds, the doubles and the port stand-ins — never a manager reached
   * around the hooks.
   */
  {
    files: ["src/components/**/*.{ts,tsx}"],
    ignores: TEST_FILES,
    rules: {
      "@typescript-eslint/no-restricted-imports": ["error", { patterns: [COMPONENTS_APP_SURFACE, WIRE_TYPES_ONLY] }],
      "no-restricted-syntax": syntaxBans({
        doors: [NO_COMPONENTS_IPC, WIRE_TYPES_ONLY, NO_PLUGIN, NO_INTEGRATION],
        production: true,
        extra: COMPONENT_RUNTIME_SURFACE,
      }),
    },
  },
  {
    files: TEST_FILES.map((pattern) => `src/components/${pattern}`),
    rules: {
      "@typescript-eslint/no-restricted-imports": ["error", { patterns: [COMPONENT_TESTS_APP_SURFACE] }],
      "no-restricted-syntax": syntaxBans({ doors: [NO_PLUGIN, NO_INTEGRATION], production: false, extra: COMPONENT_TEST_RUNTIME_SURFACE }),
    },
  },
];
