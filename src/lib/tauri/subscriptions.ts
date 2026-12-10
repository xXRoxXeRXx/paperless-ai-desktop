/**
 * Follows backend events registered through the desktop adapter's `on…` methods, which resolve
 * to their stop function only once the listener is registered. Returns one function that stops
 * them all: a listener whose registration finishes after that is removed at once, and one whose
 * registration fails is skipped. Stopping a second time does nothing.
 */
export function subscribeAll(registrations: Promise<() => void>[]): () => void {
  let stopped = false;
  const stops: (() => void)[] = [];
  for (const registration of registrations) {
    registration
      .then((unlisten) => {
        if (stopped) unlisten();
        else stops.push(unlisten);
      })
      .catch(() => {});
  }
  return () => {
    stopped = true;
    for (const stop of stops.splice(0)) stop();
  };
}
