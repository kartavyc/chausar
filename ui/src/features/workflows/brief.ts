/** Descriptions are written for agents too. The first sentence is the part for people. */
export const brief = (about: string) => about.split(/(?<=[.!?])\s/)[0] ?? about;
