import { StrictMode } from "react";
import { createRoot } from "react-dom/client";

import { BoardApp } from "./components/BoardApp";
import { FloatingPanelApp } from "./components/FloatingPanelApp";
import "./styles.css";
import type { YatdBridge } from "./types";

declare global {
  interface Window {
    yatd: YatdBridge;
  }
}

const isPanel = window.location.hash === "#panel";
document.body.classList.add(isPanel ? "mode-panel" : "mode-board");

createRoot(document.getElementById("root")!).render(
  <StrictMode>{isPanel ? <FloatingPanelApp /> : <BoardApp />}</StrictMode>,
);
