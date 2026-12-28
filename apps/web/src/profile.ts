/** The store's name in this browser: one, unless a page asks for another (`?profile=`). What the
 * browser keeps beside a store is kept by it: another profile's is not this one's. */
export const profile = new URLSearchParams(location.search).get("profile") ?? "default";
