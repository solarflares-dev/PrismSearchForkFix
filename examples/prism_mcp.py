import httpx
from mcp.server.fastmcp import FastMCP

mcp = FastMCP("PrismSearch")


@mcp.tool()
async def web_search(query: str, limit: int = 8) -> str:
    """Search the web using the local PrismSearch instance."""
    if limit < 1:
        return "The result limit must be at least 1."

    try:
        async with httpx.AsyncClient(timeout=65.0, trust_env=False) as client:
            response = await client.post(
                "http://127.0.0.1:8080/api/search", json={"q": query}
            )
    except httpx.RequestError:
        return "PrismSearch is not responding on 127.0.0.1:8080."

    try:
        data = response.json()
    except ValueError:
        return "PrismSearch returned an invalid response."

    if response.is_error:
        return data.get("error") or f"PrismSearch returned HTTP {response.status_code}."

    output = [
        f"{index}. {result['title']}\nURL: {result['url']}\nSnippet: {result['content']}"
        for index, result in enumerate(data["results"][:limit], 1)
    ]
    if not output:
        output.append("No search results found.")
    if unavailable := data.get("unavailable"):
        output.append(f"Unavailable sources: {', '.join(unavailable)}.")
    return "\n\n".join(output)


if __name__ == "__main__":
    mcp.run()
