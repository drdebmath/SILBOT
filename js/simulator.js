(function (SILBOT) {
  const { SPHERE_RADIUS, CHANNEL_COLORS, BLOCK } = SILBOT.Config;
  const { key, gridToWorld } = SILBOT.Lattice;

  class Simulator {
    constructor({ scene, cavityMap }) {
      this.scene = scene;
      this.cavityMap = cavityMap;
      this.agents = [];
      this.occupancyMap = new Map();
      this.wallMap = new Set();
      this.funnels = [];
      this.funnelMeshes = []; 
      this.isAutoFilling = false;
      this.spawnTimer = 0;
      this.solidifiedCount = 0;
      this.speedMultiplier = 1.0; 
      
      this.logger = () => {}; 
      this.sphereGeo = new THREE.SphereGeometry(SPHERE_RADIUS, 16, 16);
      this.funnelGeo = new THREE.ConeGeometry(0.8, 1.5, 16);
      this.funnelGeo.rotateX(Math.PI);
      this.funnelMat = new THREE.MeshStandardMaterial({ color: 0x333333, metalness: 0.8 });
    }

    setLogger(loggerFunc) { this.logger = loggerFunc; }

    placeFunnelAtNode(node) {
      if (this.funnels.some(f => f.x === node.x && f.z === node.z)) return;
      this.funnels.push(node);
      const funnelMesh = new THREE.Mesh(this.funnelGeo, this.funnelMat);
      const funnelPos = gridToWorld(node.x, node.y, node.z);
      funnelMesh.position.set(funnelPos.x, funnelPos.y + 1.8, funnelPos.z);
      this.scene.add(funnelMesh);
      this.funnelMeshes.push(funnelMesh);
      this.logger(`Funnel placed at Grid(${node.x}, ${node.y}, ${node.z})`);
    }

    removeFunnels() {
      this.funnelMeshes.forEach(mesh => this.scene.remove(mesh));
      this.funnelMeshes = [];
      this.funnels = [];
      this.logger("All funnels removed.");
    }

    toggleAutoFill(state) { this.isAutoFilling = state; }

    createAgentAt(x, y, z) {
      const agentKey = key(x, y, z);
      const color = CHANNEL_COLORS[Math.floor(Math.random() * CHANNEL_COLORS.length)];
      const agent = new SILBOT.Agent({ x, y, z, color, sphereGeo: this.sphereGeo, scene: this.scene, simulator: this });
      this.occupancyMap.set(agentKey, agent);
      this.agents.push(agent);
      return agent;
    }

    tryPushAgent(agent, visited) {
        if (!agent.isIdle()) return 'TRAFFIC'; 
        if (visited.has(agent)) return 'TRAPPED'; 

        visited.add(agent);

        const DOWN = [[0,-1,0],[0,-1,1],[0,-1,-1],[1,-1,0],[-1,-1,0]];
        const SIDE = [[1,0,0],[-1,0,0],[0,0,1],[0,0,-1]];
        const UP   = [[0,1,0],[0,1,1],[0,1,-1],[1,1,0],[-1,1,0]];

        const getMoves = (dirs) => {
            let moves = [];
            for (const [dx, dy, dz] of dirs) {
                const nx = agent.x + dx, ny = agent.y + dy, nz = agent.z + dz;
                const nKey = key(nx, ny, nz);
                if (!this.cavityMap.has(nKey) || this.wallMap.has(nKey)) continue; 
                moves.push({ x: nx, y: ny, z: nz, occupant: this.occupancyMap.get(nKey) });
            }
            return moves.sort(() => Math.random() - 0.5); 
        };

        const downMoves = getMoves(DOWN);
        const sideMoves = getMoves(SIDE);
        const upMoves = getMoves(UP);

        let hitTraffic = false;

        const processPass = (moves, requiresEmpty) => {
            for (const m of moves) {
                if (requiresEmpty) {
                    if (!m.occupant) {
                        agent.beginExpansion(m.x, m.y, m.z);
                        return 'SUCCESS';
                    }
                } else {
                    if (m.occupant) {
                        const res = this.tryPushAgent(m.occupant, visited);
                        if (res === 'SUCCESS') {
                            agent.beginExpansion(m.x, m.y, m.z);
                            return 'SUCCESS';
                        }
                        if (res === 'TRAFFIC') hitTraffic = true;
                    }
                }
            }
            return null;
        };

        // PRIORITY: Down > Side > Up
        let res;
        if ((res = processPass(downMoves, true))) return res;
        if ((res = processPass(sideMoves, true))) return res;
        if ((res = processPass(downMoves, false))) return res;
        if ((res = processPass(sideMoves, false))) return res;
        if ((res = processPass(upMoves, true))) return res;
        if ((res = processPass(upMoves, false))) return res;

        if (hitTraffic) return 'TRAFFIC';
        return 'TRAPPED';
    }

    pushAgent(agent) {
        this.tryPushAgent(agent, new Set());
    }

    injectParticle(funnelNode) {
      const spawnY = funnelNode.y + 1;
      const spawnKey = key(funnelNode.x, spawnY, funnelNode.z);
      
      if (this.wallMap.has(spawnKey)) return;

      if (this.occupancyMap.has(spawnKey)) {
          const blocker = this.occupancyMap.get(spawnKey);
          if (blocker && blocker.isIdle()) this.pushAgent(blocker);
          return;
      }

      const agent = this.createAgentAt(funnelNode.x, spawnY, funnelNode.z);
      if (agent) this.pushAgent(agent);
    }

    makeSolid(agent) {
      agent.solidify();
      const agentKey = key(agent.x, agent.y, agent.z);
      this.cavityMap.delete(agentKey);
      this.wallMap.add(agentKey);
      this.occupancyMap.delete(agentKey);
      this.agents = this.agents.filter(a => a !== agent);
      this.solidifiedCount++;

      if (this.solidifiedCount % 10 === 0) {
          this.logger(`Milestone: ${this.solidifiedCount} particles packed into the cavity.`);
      }
    }

    shouldSolidify(agent) {
        // 1. TOP GROUND LAYER BAN: 
        // If the particle is on the ground layer, it MUST be free to move.
        if (agent.y >= BLOCK.height - 2) return false;

        // 2. FORCED DOWNWARD CHECK:
        // Before checking edges, check if there is ANY valid, empty node below.
        // If it can move down, it MUST move, not solidify.
        const DOWN = [[0,-1,0],[0,-1,1],[0,-1,-1],[1,-1,0],[-1,-1,0]];
        for (const [dx, dy, dz] of DOWN) {
            const nKey = key(agent.x + dx, agent.y + dy, agent.z + dz);
            // If the space below is a valid cavity node, NOT a wall, and NOT occupied, it MUST move!
            if (this.cavityMap.has(nKey) && !this.wallMap.has(nKey) && !this.occupancyMap.has(nKey)) {
                return false; 
            }
        }

        // 3. EXTREME POSITION (EDGE) TRIGGER:
        // Only if it cannot move down AND touches the boundary/existing wall does it freeze.
        const SIDE = [[1,0,0],[-1,0,0],[0,0,1],[0,0,-1]];
        for (const [dx, dy, dz] of SIDE) {
            const nKey = key(agent.x + dx, agent.y + dy, agent.z + dz);
            // Touches boundary or wall -> turn grey to extend the wall layer
            if (!this.cavityMap.has(nKey) || this.wallMap.has(nKey)) {
                return true; 
            }
        }

        return false; // Still in the middle of a layer, wait for the wave
    }
     
    update(deltaTime) {
      const scaledDeltaTime = deltaTime * this.speedMultiplier;
      
      if (this.isAutoFilling && this.funnels.length > 0) {
          this.spawnTimer += scaledDeltaTime;
          if (this.spawnTimer >= 0.2) { 
            this.spawnTimer = 0;
            this.funnels.forEach(f => this.injectParticle(f));
          }
      }

      // 1. Move all agents
      [...this.agents].forEach((a) => a.update(scaledDeltaTime));

      // 2. Apply the Freezing Wave
      [...this.agents].forEach((a) => {
          if (this.shouldSolidify(a)) {
              this.makeSolid(a);
          }
      });
    }
  }

  SILBOT.Simulator = Simulator;
})(window.SILBOT);