import type { EnteredProxyHeader, ProxyHeaderProblem } from "./desktop-adapter";

/** Header name in lower case → value. */
export type FakeProxyHeaders = Map<string, { name: string; value: string }>;

/** What the demo proxy lets through. */
export const DEMO_PROXY_HEADER = { name: "X-Proxy-Auth", value: "demo" };

const RESERVED =
  /^(accept|authorization|connection|cookie|expect|host|http2-settings|idempotency-key|keep-alive|proxy-authorization|proxy-connection|range|te|trailer|transfer-encoding|upgrade|user-agent|x-api-key|(accept|content)-.*)$/i;

/** The same checks as the Rust `proxy_headers::resolve`; `stored` fills in the values left out. */
export function resolveProxyHeaders(
  entered: EnteredProxyHeader[],
  stored: FakeProxyHeaders = new Map(),
): { headers: FakeProxyHeaders } | { index: number; problem: ProxyHeaderProblem } {
  const headers: FakeProxyHeaders = new Map();
  for (const [index, row] of entered.entries()) {
    const name = row.name.trim();
    const key = name.toLowerCase();
    const value = (row.value ?? stored.get(key)?.value ?? "").trim();
    if (name === "" && value === "") continue;
    const refuse = (problem: ProxyHeaderProblem) => ({ index, problem });
    if (name === "") return refuse("incomplete");
    if (!/^[\w!#$%&'*+\-.^`|~]+$/.test(name)) return refuse("invalidName");
    if (RESERVED.test(name)) return refuse("reservedName");
    if (headers.has(key)) return refuse("duplicateName");
    if (value === "") return refuse("incomplete");
    if (!/^[ -~]+$/.test(value)) return refuse("invalidValue");
    headers.set(key, { name, value });
  }
  return { headers };
}

/** A host containing `proxy` is behind a demo proxy, which wants `DEMO_PROXY_HEADER`. */
export function demoProxyRefuses(host: string, headers: FakeProxyHeaders): boolean {
  return host.includes("proxy") && headers.get(DEMO_PROXY_HEADER.name.toLowerCase())?.value !== DEMO_PROXY_HEADER.value;
}
