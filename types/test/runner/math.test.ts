// Run by `xmas test`: describe / test / expect are globals here, with no import.
describe("math", () => {
    beforeEach(() => {});
    test("adds", () => {
        expect(1 + 1).toBe(2);
    });
    xit("is skipped", () => {});
    it("mocks", () => {
        const fn = mock(() => 1);
        fn();
        expect(fn).toHaveBeenCalled();
    });
});
export {};
