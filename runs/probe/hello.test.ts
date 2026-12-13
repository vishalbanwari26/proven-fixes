import { expect } from "jsr:@std/expect";
Deno.test("greets", async () => {
  const o = await simulation.runUntilUartLine("Hello world!", 5000);
  expect(o.kind).toBe("matched");
});
