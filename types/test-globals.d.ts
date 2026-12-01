// Opt-in: the globals a file run by `xmas test` sees.
//
// `xmas test` makes every export of xmas:test a global (runtime/src/testrun.rs calls
// __xmas_test_globals in js/test.js), plus xtest / xit / xdescribe, the skipping forms. Nothing else
// does, so this file is not part of the default entry. Add it next to the package in the tsconfig
// that covers your test files:
//
//   "types": ["xmas-types", "xmas-types/test-globals"]

/// <reference path="./index.d.ts" />

declare var describe: typeof import("xmas:test").describe;
declare var test: typeof import("xmas:test").test;
declare var it: typeof import("xmas:test").it;
declare var expect: typeof import("xmas:test").expect;
declare var beforeAll: typeof import("xmas:test").beforeAll;
declare var beforeEach: typeof import("xmas:test").beforeEach;
declare var afterAll: typeof import("xmas:test").afterAll;
declare var afterEach: typeof import("xmas:test").afterEach;
declare var mock: typeof import("xmas:test").mock;
declare var spyOn: typeof import("xmas:test").spyOn;
declare var jest: typeof import("xmas:test").jest;
declare var vi: typeof import("xmas:test").vi;
declare var setDefaultTimeout: typeof import("xmas:test").setDefaultTimeout;
/** `test.skip`. */
declare var xtest: typeof import("xmas:test").test.skip;
/** `test.skip`. */
declare var xit: typeof import("xmas:test").test.skip;
/** `describe.skip`. */
declare var xdescribe: typeof import("xmas:test").describe.skip;
