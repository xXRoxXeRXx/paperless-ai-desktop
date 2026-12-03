import { dev } from "$app/env";
import { error } from "@sveltejs/kit";

/** The token preview exists only in dev builds. */
export function load() {
  if (!dev) error(404);
}
