// xmas:semver — runtime/js/semver.js over the node-semver crate (src/modules/semver.rs).

/**
 * Semantic-version comparison, in the shape of Bun's `Bun.semver`. Only `order` is provided
 * (there is no `satisfies`).
 */
declare module "xmas:semver" {
    /**
     * Compare two versions by semver precedence: -1 if `a` is lower, 0 if equal, 1 if higher.
     * Both must be full versions (`"1.2.3"`, `"1.2.3-beta.1"`; a leading `v` is accepted); ranges and partial versions throw
     * ("Invalid version ..."), and a non-string argument throws TypeError.
     */
    export function order(a: string, b: string): -1 | 0 | 1;

    /** `{ order }`. */
    const semver: { order: typeof order };
    export default semver;
}
