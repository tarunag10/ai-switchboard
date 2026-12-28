import { render, screen, fireEvent } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { SavingsInfoDialog } from "./SavingsInfoDialog";
it("displays the supplied estimate and closes only from the explicit control or backdrop", () => {
  const onClose = vi.fn();
  render(<SavingsInfoDialog minimumEstimatedSavingsLabel="£12 estimated" onClose={onClose} />);
  fireEvent.click(screen.getByText("£12 estimated"));
  expect(onClose).not.toHaveBeenCalled();
  fireEvent.click(screen.getByRole("button", { name: "Got it" }));
  expect(onClose).toHaveBeenCalledTimes(1);
  fireEvent.click(screen.getByRole("dialog"));
  expect(onClose).toHaveBeenCalledTimes(2);
});
