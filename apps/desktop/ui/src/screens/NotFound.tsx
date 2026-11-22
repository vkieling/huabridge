import { Link } from "react-router-dom";

import { PageHeader } from "../components/ui";

export default function NotFound() {
  return (
    <>
      <PageHeader title="That screen does not exist" subtitle="The address in the hash did not match a screen." />
      <p>
        <Link className="btn" to="/">
          Back to Today
        </Link>
      </p>
    </>
  );
}
