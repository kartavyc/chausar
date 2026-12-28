import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, expect, it } from "vitest";
import { AlertForm, ChannelAlertDefault } from "@/features/channel-alerts/control";
import { prefs } from "@/kit/prefs";

const original = prefs.get();
afterEach(() => prefs.set(original));

function render(receive: boolean, disabled = false) {
  return renderToStaticMarkup(
    <AlertForm
      initial={{ mode: receive ? "finished" : "quiet", default_quiet: true, revision: "seen" }}
      busy={false}
      disabled={disabled}
      save={() => {}}
      close={() => {}}
    />,
  );
}

it("shows the channel default and the reader's separate selection in English", () => {
  prefs.set({ ...original, language: "en" });
  const html = render(true);
  expect(html).toContain("Your finished reply alerts");
  expect(html).toContain("Follow the channel default");
  expect(html).toMatch(/checked=""[^>]*\/>Notify me when replies finish/);
  expect(html).toContain("The channel default mutes finished reply alerts.");
  expect(render(true, true)).toContain('<fieldset disabled=""');
});

it("localizes personal choices and the shared default control into Hindi", () => {
  prefs.set({ ...original, language: "hi" });
  const html = render(false);
  expect(html).toContain("जवाब पूरे होने की आपकी सूचनाएँ");
  expect(html).toContain("चैनल की डिफ़ॉल्ट सेटिंग अपनाएँ");
  expect(html).toMatch(/checked=""[^>]*\/>जवाब पूरे होने की मेरी सूचनाएँ बंद रखें/);
  expect(html).not.toContain("Mute my finished reply alerts");
  const shared = renderToStaticMarkup(<ChannelAlertDefault quiet change={() => {}} />);
  expect(shared).toContain("यह डिफ़ॉल्ट सेटिंग उन पाठकों पर लागू होती है");
});
