// Bindinger i wrangler.jsonc.
declare namespace Cloudflare {
  interface Env {
    ROOM: DurableObjectNamespace;
    /** Static assets. Brukes av Worker-koden bare for SPA-reserven under /m/. */
    ASSETS?: Fetcher;
    /** Ratebegrensning per IP (valgfri: mangler lokalt og i tester). */
    RL_ROOMS?: RateLimit;
    RL_JOIN?: RateLimit;
    /** Bare i tester: overstyrer HOST_GRACE_MS (ms). */
    HOST_GRACE_MS_OVERRIDE?: string;
    /** Bare i tester: overstyrer ratebegrensningen (meldinger per sekund per mobil). */
    RATE_LIMIT_OVERRIDE?: string;
    /** Bare i tester: overstyrer hvor lenge en tilkobling kan være stille før den regnes som død (ms). */
    DEAD_AFTER_MS_OVERRIDE?: string;
  }
}
interface Env extends Cloudflare.Env {}
