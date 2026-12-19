// Bindinger i wrangler.jsonc.
declare namespace Cloudflare {
  interface Env {
    ROOM: DurableObjectNamespace;
    /** Bare i tester: overstyrer HOST_GRACE_MS (ms). */
    HOST_GRACE_MS_OVERRIDE?: string;
    /** Bare i tester: overstyrer ratebegrensningen (meldinger per sekund per mobil). */
    RATE_LIMIT_OVERRIDE?: string;
  }
}
interface Env extends Cloudflare.Env {}
