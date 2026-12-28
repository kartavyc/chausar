import { createRoot } from "react-dom/client";
import { Catalogue } from "./catalogue";
import "@/styles/base.css";

const root = document.getElementById("root");
if (root) createRoot(root).render(<Catalogue />);
