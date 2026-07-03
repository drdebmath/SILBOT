(function (SILBOT) {
  const { AGENT_SPEED, COLORS } = SILBOT.Config;
  const { gridToWorld, key, easeInOutCubic } = SILBOT.Lattice;

  const State = Object.freeze({
    CONTRACTED: 'CONTRACTED', 
    EXPANDING: 'EXPANDING', 
    WAITING: 'WAITING', 
    FINISHING_EXPANSION: 'FINISHING_EXPANSION',
    CONTRACTING: 'CONTRACTING', 
    SOLIDIFIED: 'SOLIDIFIED'
  });

  class Agent {
    constructor({ x, y, z, color, sphereGeo, scene, simulator }) {
      this.x = x; this.y = y; this.z = z;
      this.sourceX = x; this.sourceY = y; this.sourceZ = z;
      this.targetX = x; this.targetY = y; this.targetZ = z;
      
      this.wasBlocked = false; 
      this.state = State.CONTRACTED;
      this.progress = 0;
      this.simulator = simulator;
      this.scene = scene;

      this.material = new THREE.MeshStandardMaterial({ color: color, roughness: 0.2, metalness: 0.3 });
      this.mesh = new THREE.Mesh(sphereGeo, this.material);
      this.group = new THREE.Group();
      this.group.add(this.mesh);
      this.group.position.copy(gridToWorld(x, y, z));
      scene.add(this.group);
    }

    isIdle() { return this.state === State.CONTRACTED; }

    beginExpansion(targetX, targetY, targetZ) {
      if (this.state !== State.CONTRACTED) return false;
      this.targetX = targetX; this.targetY = targetY; this.targetZ = targetZ;
      this.sourceX = this.x; this.sourceY = this.y; this.sourceZ = this.z;
      this.wasBlocked = this.simulator.occupancyMap.has(key(targetX, targetY, targetZ));
      this.progress = 0;
      this.state = State.EXPANDING;
      return true;
    }

    solidify() {
      this.state = State.SOLIDIFIED;
      this.x = this.sourceX; this.y = this.sourceY; this.z = this.sourceZ;
      this.material.color.setHex(COLORS.wall);
      this.material.roughness = 0.9;
      this.material.metalness = 0.1;
      this.mesh.scale.set(1, 1, 1);
      this.group.position.copy(gridToWorld(this.x, this.y, this.z));
    }

    update(deltaTime) {
      if (this.state === State.SOLIDIFIED || this.state === State.CONTRACTED) return;

      if (this.state === State.WAITING) {
          const occupant = this.simulator.occupancyMap.get(key(this.targetX, this.targetY, this.targetZ));
          // Wait patiently until the occupant is completely out of the space
          if (!occupant || occupant === this) {
              this.state = State.FINISHING_EXPANSION;
              this.progress = 0;
          }
          this.renderPose();
          return;
      }

      this.progress += deltaTime * AGENT_SPEED * 2.0; 

      if (this.progress >= 1.0) {
        this.progress = 1.0;
        
        if (this.state === State.EXPANDING) {
            const occupant = this.simulator.occupancyMap.get(key(this.targetX, this.targetY, this.targetZ));
            if (occupant && occupant !== this) {
                this.state = State.WAITING; // Hit 40% threshold, hold position
            } else {
                this.state = State.CONTRACTING;
                this.progress = 0;
            }
        } else if (this.state === State.FINISHING_EXPANSION) {
            this.state = State.CONTRACTING;
            this.progress = 0;
        } else if (this.state === State.CONTRACTING) {
            // Move completely finished, update coordinates securely
            this.state = State.CONTRACTED;
            const srcKey = key(this.sourceX, this.sourceY, this.sourceZ);
            const tgtKey = key(this.targetX, this.targetY, this.targetZ);
            
            this.simulator.occupancyMap.delete(srcKey);
            this.simulator.occupancyMap.set(tgtKey, this);
            
            this.x = this.targetX; this.y = this.targetY; this.z = this.targetZ;
        }
      }
      this.renderPose();
    }

    renderPose() {
      const start = gridToWorld(this.sourceX, this.sourceY, this.sourceZ);
      const end = gridToWorld(this.targetX, this.targetY, this.targetZ);
      const distance = start.distanceTo(end);

      if (this.state === State.EXPANDING) {
        const eased = easeInOutCubic(this.progress);
        const stretchT = eased * (this.wasBlocked ? 0.40 : 1.0);
        this.stretch(start, end, stretchT * 0.5, stretchT, distance);
      } else if (this.state === State.WAITING) {
        this.stretch(start, end, 0.40 * 0.5, 0.40, distance); // Hold the 40% physical touch pose
      } else if (this.state === State.FINISHING_EXPANSION) {
        const eased = easeInOutCubic(this.progress);
        const stretchT = 0.40 + eased * 0.60;
        this.stretch(start, end, stretchT * 0.5, stretchT, distance);
      } else if (this.state === State.CONTRACTING) {
        const eased = easeInOutCubic(this.progress);
        this.stretch(start, end, 0.5 + eased * 0.5, 1 - eased, distance);
      } else { 
        this.group.position.copy(gridToWorld(this.x, this.y, this.z));
        this.mesh.scale.set(1, 1, 1);
        this.group.rotation.set(0, 0, 0);
      }
    }

    stretch(start, end, lerpT, stretchT, distance) {
      const pos = new THREE.Vector3().lerpVectors(start, end, lerpT);
      this.group.position.copy(pos);
      if (distance > 0.01) this.group.lookAt(end);
      const stretchZ = 1 + distance * stretchT;
      const squeezeXY = 1 - stretchT * 0.15;
      this.mesh.scale.set(squeezeXY, squeezeXY, stretchZ);
    }
  }

  SILBOT.Agent = Agent;
  SILBOT.AgentState = State;
})(window.SILBOT);