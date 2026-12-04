import { expect, test } from "@playwright/test";

test("demo admin creates tables and records that persist after reload", async ({ page }) => {
  await page.goto("/");

  await expect(page.getByRole("heading", { name: "Global EOD Incident System" })).toBeVisible();
  await page.getByRole("button", { name: "Start admin demo" }).click();
  await expect(page.getByText("Demo workspace ready.", { exact: false })).toBeVisible();
  await expect(page.getByText("Demo Administrator")).toBeVisible();
  await page.getByRole("button", { name: "Overview" }).click();
  await expect(page.getByRole("region", { name: "Workspace summary" })).toBeVisible();
  await expect(page.getByText("Accessible tables", { exact: true })).toBeVisible();
  await expect(page.getByText("Pending writes", { exact: true })).toBeVisible();
  await page.getByRole("button", { name: "Tables & data" }).click();
  await page.getByRole("button", { name: "Add sample data" }).click();
  await expect(page.getByText("3 sample records added.")).toBeVisible();

  await page.getByRole("button", { name: "Access control" }).click();
  await page.getByRole("button", { name: /Create table/ }).click();
  const createTableDialog = page.getByRole("dialog");
  await createTableDialog.getByLabel("Table name").fill("u_service_asset");
  await createTableDialog.getByLabel("Singular label").fill("Service Asset");
  await createTableDialog.getByLabel("Plural label").fill("Service Assets");
  await createTableDialog.getByRole("button", { name: "Create table", exact: true }).click();
  await expect(page.getByText('Table "u_service_asset" created.')).toBeVisible();

  await page.getByRole("button", { name: "Tables & data" }).click();
  await page.locator(".table-picker select").selectOption("u_service_asset");
  await page.getByRole("button", { name: /New record/ }).click();
  const createRecordDialog = page.getByRole("dialog");
  await createRecordDialog.getByLabel("Name").fill("AST-DEMO-001");
  await createRecordDialog.getByRole("button", { name: "Create record", exact: true }).click();
  await expect(page.getByRole("button", { name: /AST-DEMO-001/ })).toBeVisible();

  await page.reload();
  await expect(page.getByRole("heading", { name: "Global EOD Incident System" })).toBeVisible();
  await page.getByRole("button", { name: "Start admin demo" }).click();
  await expect(page.getByText("Demo workspace ready.", { exact: false })).toBeVisible();
  await page.locator(".table-picker select").selectOption("u_service_asset");
  await expect(page.getByRole("button", { name: /AST-DEMO-001/ })).toBeVisible();
});

test("demo lifecycle rejects illegal state transitions", async ({ page }) => {
  await page.goto("/");

  const result = await page.evaluate(async () => {
    const demo = await import("/src/browserDemo.ts");
    const created = await demo.browserDemoRequest<{ sys_id: string }>(
      "POST",
      "/api/v1/tables/task/records",
      JSON.stringify({
        number: "TASK-LIFECYCLE-001",
        short_description: "Lifecycle test",
        state: "new",
      }),
    );
    if (!created) throw new Error("Task creation failed.");

    await demo.browserDemoRequest(
      "PATCH",
      `/api/v1/tables/task/records/${created.sys_id}`,
      JSON.stringify({ state: "in_progress" }),
    );

    let illegalError = "";
    try {
      await demo.browserDemoRequest(
        "PATCH",
        `/api/v1/tables/task/records/${created.sys_id}`,
        JSON.stringify({ state: "new" }),
      );
    } catch (error) {
      illegalError = error instanceof Error ? error.message : String(error);
    }
    return illegalError;
  });

  expect(result).toContain("Invalid lifecycle state transition");
});
