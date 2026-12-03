/**
 * The in-app explanation of the Huawei account ID.
 *
 * It is a route rather than a sidebar item, so App settings and Connect can link to it without
 * adding another place to the navigation. This app cannot read the ID from Huawei Health itself.
 * Each panel sits in its own `.section` so the page has the same vertical rhythm as other screens.
 */

import { Link } from "react-router-dom";

import { ExternalLink } from "../components/ExternalLink";
import { PageHeader, Panel } from "../components/ui";

/** The Huawei Cloud site whose `userId` cookie the browser method reads. */
export const HUAWEI_CLOUD = "https://cloud.huawei.com/";

export default function HuaweiAccountHelp() {
  return (
    <>
      <PageHeader
        title="Huawei account"
        subtitle="What the account ID is, why pairing needs it, and how to find it."
      />

      <div className="section">
        <Panel title="What the ID is">
          <div className="stack-sm">
            <p className="note-text" style={{ margin: 0 }}>
              It is the numeric user ID of the Huawei account that the watch is bound to through
              Huawei Health. Pairing with it lets this computer connect without a factory reset.
            </p>
            <p className="note-text" style={{ margin: 0 }}>
              It is not a password and not the phone's Bluetooth name. It is usually a 17-digit
              number, though this app accepts 1–64 digits.
            </p>
          </div>
        </Panel>
      </div>

      <div className="section">
        <Panel title="Why this app needs it">
          <div className="stack-sm">
            <p className="note-text" style={{ margin: 0 }}>
              A watch that was set up with Huawei Health expects to see the same account when another
              app pairs with it. Supplying the ID lets this computer pair with the watch without a factory
              reset and without unpairing it from the phone.
            </p>
            <p className="note-text" style={{ margin: 0 }}>
              Every connection also submits the account to the watch right after the feature list.
              Without that step some watches, including the verified Watch Fit 4, close the link
              after roughly 26 seconds; the behaviour is recorded as quirk 8 in{" "}
              <span className="mono">docs/data/fit4-observed.md</span>. The ID is only used for
              pairing and for that submission.
            </p>
          </div>
        </Panel>
      </div>

      <div className="section">
        <Panel
          title="Where to find it"
          note="Huawei Health and Huawei Cloud can change, and this app cannot look the ID up for you."
        >
          <div className="stack">
            <div>
              <div className="settings-field-label">Huawei Cloud in a browser</div>
              <p className="note-text" style={{ margin: "4px 0 0" }}>
                Sign in at <ExternalLink href={HUAWEI_CLOUD}>cloud.huawei.com</ExternalLink>, open the
                browser's developer tools, and look at the cookies for that site. The cookie named{" "}
                <span className="mono">userId</span> holds the number. In Firefox it is under{" "}
                <span className="mono">Storage → Cookies</span>; in Chrome or a Chromium browser it
                is under <span className="mono">Application → Cookies</span>.
              </p>
            </div>

            <div>
              <div className="settings-field-label">On a rooted Android phone</div>
              <p className="note-text" style={{ margin: "4px 0 0" }}>
                In a root shell (Termux or ADB), run{" "}
                <span className="mono">
                  grep old_user_id /data/data/com.huawei.health/shared_prefs/login_data.xml
                </span>
                . The value shown between the tags is the account ID.
              </p>
            </div>

            <div>
              <div className="settings-field-label">Without root</div>
              <p className="note-text" style={{ margin: "4px 0 0" }}>
                It has also been reported that the official app prints the value to the Android log.
                With ADB, run <span className="mono">adb logcat</span> and search for{" "}
                <span className="mono">huid=</span>.
              </p>
            </div>
          </div>
        </Panel>
      </div>

      <div className="section">
        <Panel title="Privacy">
          <div className="stack-sm">
            <p className="note-text" style={{ margin: 0 }}>
              The ID is stored locally in{" "}
              <span className="mono">~/.config/huabridge/account.json</span> (mode 0600, directory
              0700). It is shown only masked in this app and is never sent anywhere except to the
              watch as part of pairing and the account submission. It is kept out of logs, traces and
              error messages.
            </p>
            <p className="note-text" style={{ margin: 0 }}>
              Changing the ID affects saved pairings: the credential file stores only a fingerprint
              of the ID it was paired with, so a different ID will need the watch paired again. The
              app warns before writing a change that would do that.
            </p>
            <p className="note-text" style={{ margin: 0 }}>
              <Link to="/app-settings">Open App settings</Link> to set or change the ID, or{" "}
              <Link to="/connect">go to Connect</Link>.
            </p>
          </div>
        </Panel>
      </div>
    </>
  );
}
