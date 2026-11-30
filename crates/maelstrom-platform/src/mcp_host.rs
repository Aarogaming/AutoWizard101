//! `mcp_host`: Native Rust MCP server (`rmcp`, `PROP-M2M-BUS-01` Lane 3)
//! exposing workspace discovery and host introspection without the Python hop.

use rmcp::{
    handler::server::router::tool::ToolRouter,
    model::{ServerCapabilities, ServerConfig},
    tool, tool_handler, tool_router, ServerHandler,
};

#[derive(Debug, Clone)]
pub struct MaelstromMcpServer {
    pub tool_router: ToolRouter<Self>,
    workspaces: Vec<String>,
}

#[tool_router]
impl MaelstromMcpServer {
    pub fn new(workspaces: Vec<String>) -> Self {
        Self {
            tool_router: Self::tool_router(),
            workspaces,
        }
    }

    #[tool(description = "List registered Maelstrom game workspaces")]
    async fn list_workspaces(&self) -> String {
        serde_json::to_string(&self.workspaces).unwrap_or_else(|_| "[]".to_string())
    }

    #[tool(description = "Return Maelstrom native MCP host status and lane capabilities")]
    async fn system_introspect(&self) -> String {
        serde_json::json!({
            "host": "maelstrom-platform",
            "bus": "rmcp-native",
            "workspace_count": self.workspaces.len(),
        })
        .to_string()
    }
}

#[tool_handler]
impl ServerHandler for MaelstromMcpServer {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rmcp_native_server_registers_tools_and_capabilities() {
        let server = MaelstromMcpServer::new(vec!["minecraft".into(), "wizard101".into()]);
        let info = server.get_info();
        assert!(info.capabilities.tools.is_some());
        let tools = server.tool_router.list_all();
        assert_eq!(tools.len(), 2);
    }
}
