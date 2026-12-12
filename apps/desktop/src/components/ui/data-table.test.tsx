import { fireEvent, render, screen, within } from "@testing-library/react";
import { expect, it } from "vitest";
import { DataTable } from "./data-table";

it("sorts raw amounts both ways with missing values last, then restores the original order", () => {
  const rows = [
    { id: "A", amount: 9000 },
    { id: "B", amount: null },
    { id: "C", amount: 100000 },
  ];
  render(
    <DataTable
      label="Salaries"
      rows={rows}
      rowKey={(r) => r.id}
      columns={[
        { label: "Company", value: (r) => r.id },
        {
          label: "Median",
          numeric: true,
          value: (r) => r.amount,
          render: (r) => (r.amount ? "$" + r.amount / 1000 + "k" : "—"),
        },
      ]}
    />,
  );
  const button = screen.getByRole("button", { name: "Median" });
  const order = () =>
    screen
      .getAllByRole("row")
      .slice(1)
      .map((r) => within(r).getAllByRole("cell")[0]?.textContent);
  fireEvent.click(button);
  expect(order()).toEqual(["C", "A", "B"]);
  expect(button.closest("th")).toHaveAttribute("aria-sort", "descending");
  fireEvent.click(button);
  expect(order()).toEqual(["A", "C", "B"]);
  fireEvent.click(button);
  expect(order()).toEqual(["A", "B", "C"]);
});
