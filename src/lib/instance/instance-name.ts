import type { InstanceKind } from "../tauri/desktop-adapter";

/**
 * The i18n key of the product name of a kind of Instance, for texts shared by both kinds
 * (`{instance}`): "Paperless-AI" or "Paperless-ngx".
 */
export function instanceNameKey(kind: InstanceKind): string {
  return kind === "paperlessNgx" ? "instance_name_paperless_ngx" : "instance_name_paperless_ai";
}
