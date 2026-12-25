// Every page of the docs once more as plain Markdown.
import type { APIContext } from "astro";
import { getCollection } from "astro:content";

export const getStaticPaths = async () => (await getCollection("docs")).map(({ id, body }) => ({ params: { page: id }, props: { body } }));

export const GET = ({ props }: APIContext<{ body?: string }>) => new Response(props.body);
