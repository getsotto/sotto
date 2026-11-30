import { expect, test, type Page } from "@playwright/test";
import { fixture, loginAs } from "./funnel-helpers";

async function unlock(page: Page, password: string, secretKey: string) {
  await page.getByLabel("Master password").fill(password);
  await page.getByLabel("Secret key (SK1-…)").fill(secretKey);
  await page.getByRole("button", { name: "Unlock", exact: true }).click();
}

test("a trusted reviewer can be appointed before a separate vault grant is issued", async ({ page, browser, baseURL }, testInfo) => {
  const members = `/app/orgs/${fixture.workflow_org_id}/members`;
  const environment = `/app/orgs/${fixture.workflow_org_id}/environments/${fixture.workflow_env_id}`;
  await page.goto(members);
  await loginAs(page, fixture.owner_login_code, members);
  await unlock(page, fixture.owner_password, fixture.owner_secret_key);
  await expect(page.getByRole("heading", { name: "Members of Workflow team" })).toBeVisible();

  // A retry can follow a completed grant. Reset only the membership in this scenario's organisation.
  if (testInfo.retry > 0) {
    for (const user of [fixture.invitee_user_id, fixture.requester_user_id]) {
      const reset = await page.request.delete(`/orgs/${fixture.workflow_org_id}/members/${user}`);
      expect([200, 404]).toContain(reset.status());
    }
  }

  const recipient = await browser.newContext({ baseURL });
  try {
    const other = await recipient.newPage();
    await other.goto(environment);
    await loginAs(other, fixture.requester_login_code, environment);
    const unlockRecipient = () => unlock(other, fixture.requester_password, fixture.requester_secret_key);
    await unlockRecipient();
    await expect(other.getByRole("alert")).toHaveText("Environment unavailable for this account.");
    await expect(other.getByRole("heading", { name: "Secrets" })).toHaveCount(0);

    await page.getByLabel("Invite by email").fill(fixture.invitee_email);
    await page.getByRole("button", { name: "Invite", exact: true }).click();
    const row = page.getByRole("listitem").filter({ hasText: fixture.invitee_user_id });
    await row.getByRole("button", { name: "Make admin" }).click();
    await row.getByRole("button", { name: "Confirm promotion" }).click();
    await expect(row).toContainText("admin");
    await expect(row.getByRole("button")).toHaveCount(0);

    const reviewer = await browser.newContext({ baseURL });
    try {
      const admin = await reviewer.newPage();
      await admin.goto(members);
      await loginAs(admin, fixture.invitee_login_code, members);
      const roster = await admin.request.get(`/orgs/${fixture.workflow_org_id}/members`);
      expect(await roster.json()).toContainEqual(expect.objectContaining({ user_id: fixture.invitee_user_id, role: "admin" }));
      const grant = await admin.request.get(`/environments/${fixture.workflow_env_id}/grant`);
      expect(grant.status()).toBe(404);
    } finally {
      await reviewer.close();
    }

    await page.getByLabel("Invite by email").fill(fixture.requester_email);
    await page.getByRole("button", { name: "Invite", exact: true }).click();
    await expect(page.getByRole("listitem").filter({ hasText: fixture.requester_user_id })).toBeVisible();
    await other.reload();
    await unlockRecipient();
    await expect(other.getByRole("alert")).toContainText("you have no key for this environment");
    await expect(other.getByRole("heading", { name: "Secrets" })).toHaveCount(0);

    await page.goto(environment);
    await unlock(page, fixture.owner_password, fixture.owner_secret_key);
    await page.getByLabel("Share this environment with").selectOption(fixture.requester_user_id);
    await page.getByRole("button", { name: "Share", exact: true }).click();
    await expect(page.getByText(`shared this environment with ${fixture.requester_user_id}`)).toBeVisible();

    await other.reload();
    await unlockRecipient();
    await expect(other.locator("textarea.secret-value")).toHaveCount(0);
    await other.getByRole("button", { name: fixture.secret_name }).click();
    await expect(other.getByLabel("Share this environment with")).toHaveCount(0);
    await expect(other.locator("textarea.secret-value")).toHaveValue(fixture.secret_value);

    // Even an owner of both organisations cannot open an environment under the wrong org.
    for (const path of [
      `/app/orgs/${fixture.org_id}/environments/${fixture.workflow_env_id}`,
      `/app/orgs/${fixture.workflow_org_id}/environments/stale`,
    ]) {
      await page.goto(path);
      await unlock(page, fixture.owner_password, fixture.owner_secret_key);
      await expect(page.getByRole("alert")).toHaveText("Environment unavailable for this account.");
      await expect(page.getByRole("heading", { name: "Secrets" })).toHaveCount(0);
    }
  } finally {
    await recipient.close();
  }
});
