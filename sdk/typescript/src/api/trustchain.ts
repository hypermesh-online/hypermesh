import type { HttpClient } from "../client.js";
import type {
  TrustChainFoundCertificate,
  TrustChainLogPage,
  TrustChainName,
  TrustChainStatus,
} from "../types.js";

/**
 * What anybody may ask the node behind a gateway. Getting and revoking a
 * certificate needs a node: `HyperMeshFFI.trustchainIssue` / `trustchainRevoke`.
 */
export class TrustChainApi {
  constructor(private readonly http: HttpClient) {}

  /** The node, the root its certificates hang from, and the size of its log. */
  async status(): Promise<TrustChainStatus> {
    return this.http.get<TrustChainStatus>("/api/v1/trustchain/status");
  }

  /** One page of the certificate log, from this entry on. */
  async log(from = 0): Promise<TrustChainLogPage> {
    return this.http.get<TrustChainLogPage>(
      `/api/v1/trustchain/certificates?from=${from}`,
    );
  }

  /** A certificate, and whether it was revoked. Rejects with 404 if unknown. */
  async certificate(serial: string): Promise<TrustChainFoundCertificate> {
    return this.http.get<TrustChainFoundCertificate>(
      `/api/v1/trustchain/certificates/${encodeURIComponent(serial)}`,
    );
  }

  /** The public asset with this name. Rejects with 404 if there is none. */
  async resolve(domain: string): Promise<TrustChainName> {
    return this.http.post<TrustChainName>("/api/v1/trustchain/dns/resolve", {
      domain,
    });
  }
}
