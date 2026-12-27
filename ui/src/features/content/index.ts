import { Clapperboard } from "lucide-react";
import { defineFeature, inUse } from "@/shell/feature";

/** The content studio: the library of pictures, clips and sound, the designs and videos made from them, and paid generations. */
export default defineFeature({
  id: "content",
  title: "Content",
  icon: Clapperboard,
  group: "run",
  order: 50,
  path: "/content",
  keywords: [
    "assets",
    "library",
    "brand",
    "design",
    "video",
    "reels",
    "ads",
    "thumbnails",
    "walkthrough",
    "SEO",
    "sitemap",
    "Search Console",
    "internal links",
    "AI search",
    "AI answers",
    "answer visibility",
    "citations",
    "competitors",
    "AEO",
    "generate",
  ],
  needs: ["content.assets", "content.projects", "content.generations"],
  inUse: inUse("content.assets", { limit: 1 }, (v) => v.total > 0),
  routes: {
    "/content": () => import("./screen"),
    "/content/links": () => import("./link-review"),
    "/content/visibility": () => import("./answer-visibility"),
    "/content/projects/:id": () => import("./project"),
  },
});
