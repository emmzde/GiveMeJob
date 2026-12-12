import { createRef } from "react";
import { render, screen } from "@testing-library/react";
import { describe, expect, it } from "vitest";

import { Button } from "@/components/ui/button";

describe("Button", () => {
  it.each(["default", "primary", "ghost", "danger", "emmy"] as const)(
    "uses the shared control and the %s variant",
    (variant) => {
      render(<Button variant={variant}>{variant}</Button>);

      const button = screen.getByRole("button", { name: variant });
      expect(button).toHaveClass("btn");
      expect(button).toHaveAttribute("type", "button");
      if (variant !== "default") expect(button).toHaveClass("btn-" + variant);
    },
  );

  it("forwards its button ref for dialog focus restoration", () => {
    const ref = createRef<HTMLButtonElement>();
    render(<Button ref={ref}>Trigger</Button>);

    expect(ref.current).toBe(screen.getByRole("button", { name: "Trigger" }));
  });
});
