import { describe, expect, test } from "bun:test";
import { contentSender } from "../../src/background/sender";

const ID = "hjeamaeppfbienbpfalmjlajogcadadp";

const sender = (o: Partial<chrome.runtime.MessageSender> = {}): chrome.runtime.MessageSender => ({
  id: ID,
  tab: { id: 7 } as chrome.tabs.Tab,
  frameId: 0,
  documentId: "DOC1",
  documentLifecycle: "active",
  url: "https://login.example/sign-in?next=1",
  origin: "https://login.example",
  ...o,
});

describe("content senders", () => {
  test("a page shown in a tab is accepted, with the address Chrome reports", () => {
    expect(contentSender(sender(), ID)).toEqual({ tabId: 7, frameId: 0, documentId: "DOC1", url: "https://login.example/sign-in?next=1" });
  });

  test("a sandboxed document has an opaque origin and is refused, whatever its address", () => {
    // Served from the site's own address with CSP sandbox, or framed with the sandbox attribute.
    expect(contentSender(sender({ origin: "null" }), ID)).toBeNull();
    expect(contentSender(sender({ origin: undefined }), ID)).toBeNull();
    expect(contentSender(sender({ origin: "https://evil.example" }), ID)).toBeNull();
  });

  test("documents in the back-forward cache or still prerendering are refused", () => {
    expect(contentSender(sender({ documentLifecycle: "cached" }), ID)).toBeNull();
    expect(contentSender(sender({ documentLifecycle: "prerender" }), ID)).toBeNull();
    expect(contentSender(sender({ documentLifecycle: "pending_deletion" }), ID)).toBeNull();
  });

  test("other extensions, pages without a tab and non-web addresses are refused", () => {
    expect(contentSender(sender({ id: "otherextensionid" }), ID)).toBeNull();
    expect(contentSender(sender({ tab: undefined }), ID)).toBeNull();
    expect(contentSender(sender({ url: "file:///C:/x.html", origin: "file://" }), ID)).toBeNull();
    expect(contentSender(sender({ url: "https://user:pw@login.example/", origin: "https://login.example" }), ID)).toBeNull();
  });
});
