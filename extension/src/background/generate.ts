/** Passwords handed to a page are kept by the app in its recent passwords, under the page's host. */
import { client } from "./app";
import { ClientError } from "./ops";

export async function generateFor(url: string, length: number, symbols: boolean): Promise<string> {
  try {
    return (await client.request("generate", { length, symbols, url })).password;
  } catch (e) {
    // An app from before recent passwords may refuse the extra field: behave as before.
    if (!(e instanceof ClientError) || e.code !== "invalid") throw e;
    return (await client.request("generate", { length, symbols })).password;
  }
}
