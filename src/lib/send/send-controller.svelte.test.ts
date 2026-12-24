import { fireEvent, render, screen } from "@testing-library/svelte";
import { locale } from "svelte-i18n";
import { describe, expect, it, onTestFinished, vi } from "vitest";
import { AppController } from "../app/app-controller.svelte";
import type { Account } from "../tauri/desktop-adapter";
import { FakeDesktopAdapter } from "../tauri/fake-desktop-adapter";
import SendDialog from "./SendDialog.svelte";
import { SendController } from "./send-controller.svelte";

const anna: Account = {
  id: 1,
  kind: "paperlessAi",
  instanceUrl: "https://paperless.example.com",
  userId: "1",
  displayName: "Anna",
  name: "Private",
};
const company: Account = { ...anna, id: 2, kind: "paperlessNgx", userId: "2", name: "Company" };
const SCAN = "/home/anna/Downloads/scan.pdf";
const LETTER = "/home/anna/Downloads/letter.pdf";

/** The app with these Accounts, and the controller following the file manager. */
async function start(accounts: { account: Account; signedIn: boolean }[]) {
  const fake = new FakeDesktopAdapter({ accounts });
  const app = new AppController(fake);
  await app.load();
  const send = new SendController(fake, app);
  onTestFinished(send.watch());
  return { fake, app, send };
}
const settled = (send: SendController, kind: string) => vi.waitFor(() => expect(send.view?.kind).toBe(kind));
const files = async (fake: FakeDesktopAdapter, id: number) =>
  (await fake.forAccount(id).listActivity()).map((entry) => entry.relativePath);

describe("SendController", () => {
  it("sends to the only signed-in Account at once and opens it", async () => {
    const { fake, app, send } = await start([
      { account: company, signedIn: false },
      { account: anna, signedIn: true },
    ]);
    app.openPage("settings");
    fake.sendFromFileManager([SCAN, LETTER]);
    await settled(send, "done");
    expect(send.view).toMatchObject({ report: { queued: 2, alreadySynchronized: 0, refused: [] } });
    expect((await files(fake, 1)).sort()).toEqual(["letter.pdf", "scan.pdf"]);
    expect(app.page).toBe("account");
    expect(app.selected?.id).toBe(1);
    send.close();
    expect(send.view).toBeNull();
  });

  it("asks which Account with several, and sends to no other", async () => {
    const { fake, app, send } = await start([
      { account: anna, signedIn: true },
      { account: company, signedIn: true },
    ]);
    app.openAccount(2);
    fake.sendFromFileManager([SCAN]);
    await settled(send, "choose");
    expect(send.accountId).toBe(2);
    send.accountId = 1;
    // More files while the question is open: the choice stays.
    fake.sendFromFileManager([LETTER, SCAN]);
    await vi.waitFor(() => expect(send.paths).toEqual([SCAN, LETTER]));
    expect(send.accountId).toBe(1);
    await send.confirm();
    expect(await files(fake, 1)).toHaveLength(2);
    expect(await files(fake, 2)).toEqual([]);
  });

  it("drops the files when the user cancels the question", async () => {
    const { fake, send } = await start([
      { account: anna, signedIn: true },
      { account: company, signedIn: true },
    ]);
    fake.sendFromFileManager([SCAN]);
    await settled(send, "choose");
    send.close();
    await send.check();
    expect(send.view).toBeNull();
    expect(send.paths).toEqual([]);
  });

  it("keeps files that arrive while others are sent, and asks for them afterwards", async () => {
    const { fake, send } = await start([
      { account: anna, signedIn: true },
      { account: company, signedIn: true },
    ]);
    fake.sendFromFileManager([SCAN]);
    await settled(send, "choose");
    const release = fake.holdNext("sendFiles");
    const sending = send.confirm();
    expect(send.view?.kind).toBe("sending");
    send.close();
    expect(send.view?.kind).toBe("sending");
    fake.sendFromFileManager([LETTER]);
    await vi.waitFor(() => expect(send.paths).toEqual([LETTER]));
    release();
    await sending;
    expect(send.view?.kind).toBe("done");
    send.close();
    await settled(send, "choose");
    expect(send.paths).toEqual([LETTER]);
  });

  it("asks again when the chosen Account is not signed in any more", async () => {
    const { fake, app, send } = await start([
      { account: anna, signedIn: true },
      { account: company, signedIn: true },
    ]);
    fake.sendFromFileManager([SCAN]);
    await settled(send, "choose");
    await app.sessions[0].signOut();
    await app.sessions[1].signOut();
    await send.confirm();
    expect(send.view?.kind).toBe("noAccount");
    expect(await files(fake, 1)).toEqual([]);
  });

  it("leaves the files in the backend until the Accounts are known", async () => {
    const fake = new FakeDesktopAdapter({ accounts: [{ account: anna, signedIn: true }] });
    const app = new AppController(fake);
    const send = new SendController(fake, app);
    fake.sendFromFileManager([SCAN]);
    await send.check();
    expect(send.view).toBeNull();
    await app.load();
    await send.check();
    expect(send.view?.kind).toBe("done");
  });

  it("offers another try when the files cannot be queued", async () => {
    const { fake, send } = await start([{ account: anna, signedIn: true }]);
    fake.failNext("sendFiles");
    fake.sendFromFileManager([SCAN]);
    await settled(send, "failed");
    await send.retry();
    expect(send.view?.kind).toBe("done");
    expect(await files(fake, 1)).toEqual(["scan.pdf"]);
  });

  it("says what holds the files up", async () => {
    const { fake, send } = await start([{ account: anna, signedIn: true }]);
    await fake.forAccount(1).pauseSync();
    fake.sendFromFileManager([SCAN]);
    await settled(send, "done");
    await vi.waitFor(() => expect(send.heldUpBy).toBe("paused"));
    await fake.forAccount(1).resumeSync();
    expect(send.heldUpBy).toBeNull();
    fake.forAccount(1).setSyncStatus("offline");
    expect(send.heldUpBy).toBe("offline");
  });
});

describe("SendDialog", () => {
  it("asks for the Account and sends with the keyboard's Enter button", async () => {
    await locale.set("en");
    const { fake, send } = await start([
      { account: anna, signedIn: true },
      { account: company, signedIn: true },
    ]);
    fake.sendFromFileManager([SCAN]);
    await settled(send, "choose");
    render(SendDialog, { controller: send });
    expect(screen.getByText("scan.pdf")).toBeInTheDocument();
    await fireEvent.click(screen.getByRole("radio", { name: /Company/ }));
    const button = screen.getByRole("button", { name: "Send" });
    expect(button).toHaveFocus();
    await fireEvent.click(button);
    await vi.waitFor(() => expect(screen.getByTestId("send-queued")).toHaveTextContent("1 file is on its way"));
    expect(screen.getByTestId("send-account")).toHaveTextContent("Company");
    expect(await files(fake, 2)).toEqual(["scan.pdf"]);
  });

  it("names each file that was not sent, with the reason", async () => {
    await locale.set("en");
    const { fake, send } = await start([{ account: anna, signedIn: true }]);
    fake.sendFromFileManager(["C:\\Tools\\setup.exe", "C:\\Scans", "C:\\locked.pdf", "C:\\missing.pdf", "C:\\~$a.pdf"]);
    await settled(send, "done");
    render(SendDialog, { controller: send });
    const refused = screen.getByTestId("send-refused");
    expect(refused).toHaveTextContent("5 files were not sent:");
    expect(refused).toHaveTextContent("setup.exe Paperless-AI does not take this type of file");
    expect(refused).toHaveTextContent("Scans Folders can't be sent");
    expect(refused).toHaveTextContent("locked.pdf The file could not be read. Access is denied. (os error 5)");
    expect(refused).toHaveTextContent("missing.pdf The file no longer exists.");
    expect(refused).toHaveTextContent("~$a.pdf Hidden and temporary files are not sent.");
    expect(screen.queryByTestId("send-queued")).toBeNull();
  });

  it("asks to sign in when no Account is signed in", async () => {
    await locale.set("en");
    const { fake, send } = await start([{ account: anna, signedIn: false }]);
    fake.sendFromFileManager([SCAN]);
    await settled(send, "noAccount");
    render(SendDialog, { controller: send });
    expect(screen.getByTestId("send-no-account")).toHaveTextContent("nothing was sent");
    await fireEvent.click(screen.getByRole("button", { name: "OK" }));
    expect(send.view).toBeNull();
  });
});
