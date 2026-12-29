import type { StateWords } from "@/kit";

/** Money states in the owner's words. Waiting on a customer is not waiting on the owner. */
export const WORDS: StateWords = {
  issued: ["quiet", "Waiting for payment"],
  part_paid: ["quiet", "Partly paid"],
  paid: ["done", "Paid"],
  void: ["quiet", "Cancelled"],
  discarded: ["quiet", "Discarded"],
  pending: ["quiet", "Waiting to clear"],
  cleared: ["done", "Cleared"],
  bounced: ["trouble", "Bounced"],
  reversed: ["quiet", "Taken back"],
  sent: ["quiet", "With the customer"],
  accepted: ["done", "Agreed"],
  declined: ["quiet", "Said no"],
  expired: ["quiet", "Ran out"],
  withdrawn: ["quiet", "Taken back"],
  open: ["quiet", "Being delivered"],
  delivered: ["quiet", "Delivered"],
  closed: ["done", "Closed"],
  active: ["done", "Running"],
  ended: ["quiet", "Ended"],
  unmatched: ["needs", "Not matched yet"],
  matched: ["done", "Matched"],
  ignored: ["quiet", "Already set aside"],
};
