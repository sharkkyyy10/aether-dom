// Keys of the phone. The signing key cannot be exported, not even by this page.
import { base64url, hex, type Push, unhex } from "./channel.ts";
import type { Shape } from "./slip.ts";

const text = new TextEncoder();
/** Has to match `Seal::bytes` in crates/aether-core/src/seal.rs. */
const MARK = "aether-seal-v1\n";

export interface Signer {
  key: string;
  pair: CryptoKeyPair;
}

export async function newSigner(): Promise<Signer> {
  const pair = (await crypto.subtle.generateKey("Ed25519", false, ["sign", "verify"])) as CryptoKeyPair;
  return { pair, key: hex(await crypto.subtle.exportKey("raw", pair.publicKey)) };
}

/** Signs the text itself, which is also what the slip was drawn from. */
export const sign = async (signer: Signer, seal: string) =>
  hex(await crypto.subtle.sign("Ed25519", signer.pair.privateKey, text.encode(MARK + seal)));

export async function verify(seal: string, key: string, sig: string): Promise<boolean> {
  const own = await crypto.subtle.importKey("raw", unhex(key), "Ed25519", false, ["verify"]);
  return crypto.subtle.verify("Ed25519", own, unhex(sig), text.encode(MARK + seal));
}

/** Puts the signature into the text that was signed. */
export function complete(seal: string, sig: string): string {
  const end = '"sig":""}';
  if (!seal.endsWith(end) || !/^[0-9a-f]{128}$/.test(sig))
    throw new Error("this is not an unsigned approval");
  return `${seal.slice(0, -end.length)}"sig":"${sig}"}`;
}

/** Reads what the browser asks for, and refuses anything that this phone should not sign. */
export function readAsk(seal: string, key: string, now = Date.now() / 1000): Shape["Seal"] {
  const s = JSON.parse(seal) as Shape["Seal"] & { aether_seal: number };
  if (s.aether_seal !== 1 || s.sig !== "" || s.key !== key)
    throw new Error("this request is not for this phone");
  if (s.expires < now) throw new Error("this request is too old");
  if (s.expires > now + 3600) throw new Error("this approval would last too long");
  return s;
}

/** Subscribes to wake-up calls with a key pair that is made here and handed to the paired browser. */
export async function subscribe(worker: ServiceWorkerRegistration): Promise<Push> {
  await (await worker.pushManager.getSubscription())?.unsubscribe();
  const pair = await crypto.subtle.generateKey({ name: "ECDSA", namedCurve: "P-256" }, true, ["sign"]);
  const raw = await crypto.subtle.exportKey("raw", pair.publicKey);
  const sub = await worker.pushManager.subscribe({ userVisibleOnly: true, applicationServerKey: raw });
  const jwk = await crypto.subtle.exportKey("jwk", pair.privateKey);
  return { endpoint: sub.endpoint, jwk, key: base64url(raw) };
}

/** Wakes the phone up. The call is empty: the push service learns that something waits, not what. */
export async function knock({ endpoint, jwk, key }: Push, contact: string): Promise<boolean> {
  const part = (v: object) => base64url(text.encode(JSON.stringify(v)));
  const exp = Math.floor(Date.now() / 1000) + 3600;
  const claims = `${part({ typ: "JWT", alg: "ES256" })}.${part({ aud: new URL(endpoint).origin, exp, sub: contact })}`;
  const curve = { name: "ECDSA", namedCurve: "P-256" };
  const own = await crypto.subtle.importKey("jwk", jwk, curve, false, ["sign"]);
  const sig = await crypto.subtle.sign({ name: "ECDSA", hash: "SHA-256" }, own, text.encode(claims));
  const res = await fetch(endpoint, {
    method: "POST",
    credentials: "omit",
    headers: { TTL: "600", Urgency: "high", Authorization: `vapid t=${claims}.${base64url(sig)}, k=${key}` },
  });
  return res.ok;
}
