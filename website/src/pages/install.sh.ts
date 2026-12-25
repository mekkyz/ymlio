// The script of the repository at a short address, for curl.
import script from "../../../install.sh?raw";

export const GET = () => new Response(script);
