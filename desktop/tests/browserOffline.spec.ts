import { expect, test } from "@playwright/test";

test("pending mutations survive a page reload", async ({ page }) => {
  await page.goto("/");

  await page.evaluate(async () => {
    const offline = await import("/src/browserOffline.ts");
    await offline.addPendingMutation({
      id: "offline-restart-test",
      endpoint: "http://127.0.0.1:1421",
      userId: "offline-user",
      method: "PATCH",
      path: "/api/v1/tables/task/records/offline-record",
      body: JSON.stringify({ short_description: "persisted" }),
      contentType: "application/json",
      createdAt: Date.now(),
      localRecord: null,
      lastError: null,
      attemptCount: 0,
      lastAttemptAt: null,
      nextAttemptAt: null,
    });
  });

  await page.reload();

  const restored = await page.evaluate(async () => {
    const offline = await import("/src/browserOffline.ts");
    return offline.listPendingMutations(
      "http://127.0.0.1:1421",
      "offline-user",
    );
  });

  expect(restored).toHaveLength(1);
  expect(restored[0].id).toBe("offline-restart-test");
  expect(restored[0].body).toContain("persisted");

  await page.evaluate(async () => {
    const offline = await import("/src/browserOffline.ts");
    await offline.removePendingMutation("offline-restart-test");
  });

  await page.reload();
  const remaining = await page.evaluate(async () => {
    const offline = await import("/src/browserOffline.ts");
    return offline.countPendingMutationsForEndpoint("http://127.0.0.1:1421");
  });
  expect(remaining).toBe(0);
});
