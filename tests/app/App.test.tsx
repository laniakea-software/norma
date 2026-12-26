import { render, screen } from "@testing-library/react";
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { afterEach, describe, expect, it } from "vitest";

import App from "../../app/App";

afterEach(() => {
  clearMocks();
});

describe("Welcome page", () => {
  it("shows the title, the generated db file name, and the backend status", async () => {
    mockIPC((cmd) => {
      if (cmd === "get_db_status") return { open: false, encrypted: false };
    });

    render(<App />);

    expect(await screen.findByText("Welcome to Norma")).toBeInTheDocument();
    expect(screen.getByText(/norma\.db/)).toBeInTheDocument();
    expect(
      await screen.findByText(/Rust backend reachable/),
    ).toBeInTheDocument();
  });

  it("reports when the backend cannot be reached", async () => {
    mockIPC(() => {
      throw new Error("ipc unavailable");
    });

    render(<App />);

    expect(
      await screen.findByText(/Could not reach the Rust backend/),
    ).toBeInTheDocument();
  });
});
